//! Đề kiểm tra lý thuyết (exam đợt 1): mô hình câu hỏi, phân tích văn bản
//! đề giáo viên dán vào, kiểm tra tính hợp lệ, lưu trữ (có đáp án), payload
//! JSON gửi học sinh (không đáp án, đảo câu/phương án theo seed) và chấm tự
//! động phần khách quan.
//!
//! Điểm dùng đơn vị milli (1000 = 1 điểm, tổng mặc định 10 000 = 10 điểm)
//! để tránh số thực trong lưu trữ/chấm điểm.
//!
//! Quy ước `correct` theo loại câu:
//! - `Mcq`: đúng một mã phương án, ví dụ `["C"]`.
//! - `TrueFalse`: song song với `options`, `"1"` = ý đúng, `"0"` = ý sai.
//! - `Fill`: mỗi phần tử là một chỗ trống, các đáp án chấp nhận cách nhau
//!   bằng `|`, ví dụ `["ROM|Read Only Memory"]`.
//! - `Essay`: `correct[0]` là gợi ý/hướng dẫn chấm (nếu có), không phải
//!   đáp án để chấm tự động.
//!
//! Quy ước `Answer::values`:
//! - `Mcq`: `["C"]` (mã phương án đã chọn).
//! - `TrueFalse`: song song với `options` **theo thứ tự gốc** (a, b, c, …),
//!   mỗi phần tử `"1"`/`"0"`. Payload học sinh đảo phương án nhưng vẫn giữ
//!   `id` gốc của từng phương án, nên phía học sinh phải sắp lại `values`
//!   theo `id` trước khi gửi; `prior` trong payload đã được sắp theo thứ tự
//!   hiển thị để giao diện khôi phục đúng trạng thái đã chọn.
//! - `Fill`: mỗi phần tử là nội dung điền vào một chỗ trống, theo thứ tự
//!   chỗ trống xuất hiện trong đề.
//! - `Essay`: `values` rỗng, bài làm nằm ở `Answer::text`.

/// Loại câu hỏi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Trắc nghiệm một đáp án đúng (phương án A, B, C, D…).
    Mcq,
    /// Đúng/Sai từng ý (ý a, b, c, d…).
    TrueFalse,
    /// Điền khuyết.
    Fill,
    /// Tự luận (giáo viên chấm tay).
    Essay,
}

impl Kind {
    /// Mã ngắn dùng trong lưu trữ và payload JSON học sinh.
    pub fn code(self) -> &'static str {
        match self {
            Kind::Mcq => "mcq",
            Kind::TrueFalse => "true_false",
            Kind::Fill => "fill",
            Kind::Essay => "essay",
        }
    }

    fn from_code(code: &str) -> Option<Kind> {
        match code {
            "mcq" => Some(Kind::Mcq),
            "true_false" => Some(Kind::TrueFalse),
            "fill" => Some(Kind::Fill),
            "essay" => Some(Kind::Essay),
            _ => None,
        }
    }

    /// Tên tiếng Việt để hiện trong thông báo lỗi.
    pub fn label_vi(self) -> &'static str {
        match self {
            Kind::Mcq => "trắc nghiệm",
            Kind::TrueFalse => "Đúng/Sai",
            Kind::Fill => "điền khuyết",
            Kind::Essay => "tự luận",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub kind: Kind,
    pub text: String,
    /// `(mã, nội dung)`, ví dụ `("A", "Hà Nội")` hoặc `("a", "Ý thứ nhất")`.
    /// Rỗng với câu điền khuyết/tự luận.
    pub options: Vec<(String, String)>,
    /// Xem quy ước ở đầu module.
    pub correct: Vec<String>,
    pub points_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exam {
    pub id: String,
    pub title: String,
    pub subject: String,
    /// Khối/lớp dạng chuỗi tự do, ví dụ `"7"` hoặc `"7A9"`.
    pub grade: String,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Answer {
    pub qid: String,
    pub values: Vec<String>,
    pub text: String,
}

/// Kết quả chấm tự động. `per_question` theo đúng thứ tự câu trong đề:
/// `(qid, điểm đạt milli, điểm tối đa milli, đúng trọn vẹn?)` — `None` khi
/// câu tự luận có bài làm đang chờ giáo viên chấm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grade {
    pub auto_milli: i64,
    pub max_milli: i64,
    /// Số câu tự luận có bài làm (chưa chấm). Câu tự luận bỏ trống tính
    /// 0 điểm, không chờ chấm.
    pub pending_essay: usize,
    pub per_question: Vec<(String, i64, i64, Option<bool>)>,
}

/// Tổng điểm mặc định khi giáo viên không ghi điểm từng câu: 10 điểm.
pub const DEFAULT_TOTAL_MILLI: i64 = 10_000;

// ---------------------------------------------------------------------------
// Phân tích văn bản đề
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Builder {
    kind: Option<Kind>,
    points_milli: Option<i64>,
    text_parts: Vec<String>,
    /// `(chữ cái gốc, nội dung, có dấu * là đáp án/ý đúng)`.
    options: Vec<(char, String, bool)>,
    hint_parts: Vec<String>,
    in_hint: bool,
    answer_line: Option<String>,
}

impl Builder {
    fn push_text_line(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if self.in_hint {
            self.hint_parts.push(line.to_string());
            return;
        }
        // Dòng tiếp nối khi đã có phương án: thuộc về phương án cuối
        // (phương án bị xuống dòng), trừ khi là dòng gợi ý/đáp án đã xử lý
        // ở tầng trên.
        if let Some((_, opt_text, _)) = self.options.last_mut() {
            if !opt_text.is_empty() {
                opt_text.push(' ');
            }
            opt_text.push_str(line);
        } else {
            self.text_parts.push(line.to_string());
        }
    }
}

/// Bỏ dấu tiếng Việt cơ bản để nhận diện từ khóa (`Câu`, `Gợi ý`, `Đáp án`,
/// `điểm`) kể cả khi giáo viên gõ không dấu. Chỉ dùng cho so khớp từ khóa,
/// không dùng cho nội dung đề.
fn fold_vi(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ'
            | 'ẩ' | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ'
            | 'Â' | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ'
            | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ'
            | 'ở' | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ'
            | 'Ơ' | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ'
            | 'Ũ' | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Đọc số điểm dạng `0.5`, `0,5`, `2`, `1.25` thành milli, làm tròn tới
/// milli gần nhất. Trả `None` nếu không phải số dương hợp lệ.
fn parse_points_milli(raw: &str) -> Option<i64> {
    let raw = raw.trim().replace(',', ".");
    if raw.is_empty() || raw.matches('.').count() > 1 {
        return None;
    }
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, f),
        None => (raw.as_str(), ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_digit())
        || !frac_part.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let int_val: i64 = if int_part.is_empty() {
        0
    } else {
        int_part.parse().ok()?
    };
    // Phần thập phân: lấy 3 chữ số đầu, chữ số thứ 4 để làm tròn.
    let mut frac_milli: i64 = 0;
    let digits: Vec<u8> = frac_part.bytes().collect();
    for i in 0..3 {
        frac_milli *= 10;
        if let Some(d) = digits.get(i) {
            frac_milli += (d - b'0') as i64;
        }
    }
    if digits.get(3).is_some_and(|d| *d >= b'5') {
        frac_milli += 1;
    }
    let total = int_val.checked_mul(1000)?.checked_add(frac_milli)?;
    if total <= 0 {
        None
    } else {
        Some(total)
    }
}

/// Nhận diện thẻ loại câu ở đầu dòng: `[MCQ]`, `[DS|diem=0.5]`,
/// `[DIEN]`, `[TL]`, cũng chấp nhận `[MCQ]|diem=0.5` và `[MCQ diem=0.5]`.
/// Trả `(loại, điểm milli nếu ghi, phần còn lại của dòng, lỗi điểm)`.
fn parse_tag(line: &str) -> Option<(Kind, Option<i64>, &str, Option<String>)> {
    let line = line.trim_start();
    let inner_end = line.find(']')?;
    if !line.starts_with('[') {
        return None;
    }
    let inner = &line[1..inner_end];
    let mut parts = inner.split(|c| c == '|' || c == ' ' || c == '\t');
    let name = fold_vi(parts.next()?.trim()).to_ascii_uppercase();
    let kind = match name.as_str() {
        "MCQ" | "TN" => Kind::Mcq,
        "DS" => Kind::TrueFalse,
        "DIEN" => Kind::Fill,
        "TL" => Kind::Essay,
        _ => return None,
    };
    let mut points = None;
    let mut error = None;
    let read_points = |spec: &str, points: &mut Option<i64>, error: &mut Option<String>| {
        let spec = spec.trim();
        if spec.is_empty() {
            return;
        }
        let folded = fold_vi(spec);
        if let Some(value) = folded.strip_prefix("diem=") {
            match parse_points_milli(value) {
                Some(p) => *points = Some(p),
                None => *error = Some(format!(
                    "Điểm ghi trong thẻ [{name}] không hợp lệ: \"{spec}\" (ví dụ đúng: |diem=0.5)."
                )),
            }
        }
    };
    for part in parts {
        read_points(part, &mut points, &mut error);
    }
    let mut rest = line[inner_end + 1..].trim_start();
    // Dạng [MCQ]|diem=0.5 phần còn lại...
    if let Some(after_pipe) = rest.strip_prefix('|') {
        let spec_end = after_pipe
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after_pipe.len());
        read_points(&after_pipe[..spec_end], &mut points, &mut error);
        rest = after_pipe[spec_end..].trim_start();
    }
    Some((kind, points, rest, error))
}

/// Nhận diện mốc `Câu n:` / `Câu n.` / `Cau n)` ở đầu đoạn, kể cả dạng
/// `Câu n (0,5 điểm):`. Trả `(điểm milli nếu ghi trong ngoặc, phần còn lại)`.
fn parse_question_marker(s: &str) -> Option<(Option<i64>, &str)> {
    let s = s.trim_start();
    // "Câu"/"Cau" dài 3 ký tự (C + â/a + u); cắt theo ký tự để không vỡ UTF-8.
    let mut chars = s.char_indices();
    let _ = chars.next()?;
    let second = chars.next()?.1;
    let third = chars.next()?.1;
    if !s.starts_with(['C', 'c'])
        || !matches!(second, 'â' | 'a' | 'Â' | 'A')
        || !matches!(third, 'u' | 'U')
    {
        return None;
    }
    let after_word = &s[chars.next().map(|(i, _)| i).unwrap_or(s.len())..];
    // Sau "Câu" phải là khoảng trắng rồi tới số, tránh khớp từ như "Câu lạc bộ".
    if !after_word.starts_with(|c: char| c.is_whitespace()) {
        return None;
    }
    let after_word = after_word.trim_start();
    let digits_len = after_word
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_digit())
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    if digits_len == 0 {
        return None;
    }
    let mut rest = after_word[digits_len..].trim_start();
    let mut points = None;
    // (0,5 điểm) / (0.5đ) ngay sau số câu.
    if let Some(paren) = rest.strip_prefix('(') {
        if let Some(close) = paren.find(')') {
            let inside = fold_vi(paren[..close].trim());
            let number = inside
                .strip_suffix("diem")
                .or_else(|| inside.strip_suffix('d'))
                .map(str::trim);
            if let Some(number) = number {
                if let Some(p) = parse_points_milli(number) {
                    points = Some(p);
                    rest = paren[close + 1..].trim_start();
                }
            }
        }
    }
    // Dấu phân cách bắt buộc: ':' '.' hoặc ')'.
    let mut rest_chars = rest.chars();
    match rest_chars.next() {
        Some(':' | '.' | ')') => Some((points, rest_chars.as_str().trim_start())),
        _ => None,
    }
}

/// Một mốc phương án tìm thấy trong dòng.
struct OptionMark {
    /// Vị trí byte bắt đầu mốc (gồm dấu `*` nếu có).
    start: usize,
    /// Vị trí byte bắt đầu nội dung phương án (sau `A.` / `a)`).
    content_start: usize,
    letter: char,
    marked: bool,
}

/// Tìm mốc phương án cho chữ cái kỳ vọng (`A`/`a`…) trong `line` kể từ
/// `from`. Mốc hợp lệ khi đứng đầu dòng hoặc sau khoảng trắng, dạng
/// `A.` `A)` `*A.` `A*.` (và chữ thường tương tự).
fn find_option_mark(line: &str, from: usize, expected: char) -> Option<OptionMark> {
    let bytes = line.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        // Chỉ xét đầu dòng hoặc ngay sau khoảng trắng.
        if i > 0 && !bytes[i - 1].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut marked = false;
        if bytes[j] == b'*' {
            marked = true;
            j += 1;
            // Chấp nhận "* C." ngoài dạng chuẩn "*C.".
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
        }
        if j < bytes.len() && bytes[j] == expected as u8 {
            let mut k = j + 1;
            if k < bytes.len() && bytes[k] == b'*' {
                marked = true;
                k += 1;
            }
            if k < bytes.len() && (bytes[k] == b'.' || bytes[k] == b')') {
                let after = k + 1;
                // Sau dấu phải là khoảng trắng hoặc hết dòng, để không khớp
                // số thập phân/ký hiệu trong nội dung như "A.B".
                if after >= bytes.len() || bytes[after].is_ascii_whitespace() {
                    return Some(OptionMark {
                        start: i,
                        content_start: after,
                        letter: expected,
                        marked,
                    });
                }
            }
        }
        i += 1;
    }
    None
}

/// Tách các phương án trong một dòng. Chỉ nhận dãy chữ cái liên tiếp bắt
/// đầu từ phương án kỳ vọng tiếp theo (A/a nếu chưa có phương án nào), để
/// chữ cái rời trong nội dung câu hỏi không bị hiểu nhầm là phương án.
/// Trả `(phần chữ trước phương án đầu tiên, các phương án tách được)`;
/// nếu không có phương án nào, phần chữ là toàn bộ dòng.
fn split_options(
    line: &str,
    existing: &[(char, String, bool)],
) -> (String, Vec<(char, String, bool)>) {
    // Chữ cái kỳ vọng: tiếp nối dãy đã có; nếu chưa có, thử cả 'A' và 'a'
    // và lấy mốc xuất hiện trước.
    let first_expected: char = match existing.last() {
        Some((last, _, _)) => (*last as u8 + 1) as char,
        None => {
            let upper = find_option_mark(line, 0, 'A');
            let lower = find_option_mark(line, 0, 'a');
            match (upper, lower) {
                (Some(u), Some(l)) if l.start < u.start => 'a',
                (Some(_), _) => 'A',
                (None, Some(_)) => 'a',
                (None, None) => return (line.trim().to_string(), Vec::new()),
            }
        }
    };
    if !(b'A'..=b'H').contains(&(first_expected.to_ascii_uppercase() as u8)) {
        return (line.trim().to_string(), Vec::new());
    }
    let mut marks: Vec<OptionMark> = Vec::new();
    let mut expected = first_expected;
    let mut search_from = 0usize;
    loop {
        if expected.to_ascii_uppercase() > 'H' {
            break;
        }
        match find_option_mark(line, search_from, expected) {
            Some(mark) => {
                search_from = mark.content_start;
                marks.push(mark);
                expected = (expected as u8 + 1) as char;
            }
            None => break,
        }
    }
    if marks.is_empty() {
        return (line.trim().to_string(), Vec::new());
    }
    let prefix = line[..marks[0].start].trim().to_string();
    let mut options = Vec::new();
    for (idx, mark) in marks.iter().enumerate() {
        let end = marks.get(idx + 1).map(|m| m.start).unwrap_or(line.len());
        let text = line[mark.content_start..end].trim().to_string();
        options.push((mark.letter, text, mark.marked));
    }
    (prefix, options)
}

/// Dòng bắt đầu bằng từ khóa cho trước (không phân biệt dấu/hoa thường),
/// theo sau là `:` — ví dụ `Gợi ý:`, `Đáp án:`. Trả phần nội dung sau `:`.
fn keyword_line<'a>(line: &'a str, keywords: &[&str]) -> Option<&'a str> {
    let trimmed = line.trim_start();
    let colon = trimmed.find(':')?;
    let head = fold_vi(trimmed[..colon].trim());
    if keywords.contains(&head.as_str()) {
        Some(trimmed[colon + 1..].trim())
    } else {
        None
    }
}

/// Tách các chỗ trống `[[đáp án|đáp án khác]]` khỏi nội dung câu: trả nội
/// dung đã thay chỗ trống bằng `____` và danh sách đáp án từng chỗ trống
/// (giữ nguyên dạng `a|b`). `[[ ]]` rỗng cho đáp án rỗng để validate báo lỗi.
fn extract_blanks(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut blanks = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let after_open = &rest[open + 2..];
        match after_open.find("]]") {
            Some(close) => {
                out.push_str(&rest[..open]);
                out.push_str("____");
                blanks.push(after_open[..close].trim().to_string());
                rest = &after_open[close + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    (out, blanks)
}

/// Thay mọi `[[...]]` bằng `____` (dùng cho payload học sinh, kể cả khi đề
/// được dựng tay mà nội dung còn chứa đáp án trong ngoặc).
fn blank_out(text: &str) -> String {
    extract_blanks(text).0
}

/// Đọc dòng `Đáp án:` cho câu trắc nghiệm/Đúng-Sai khi không đánh dấu `*`.
fn correct_from_answer_line(kind: Kind, options: &[(String, String)], line: &str) -> Vec<String> {
    match kind {
        Kind::Mcq => {
            // "C", "Đáp án C", "c." → lấy chữ cái phương án đầu tiên khớp.
            for ch in line.chars() {
                let upper = ch.to_ascii_uppercase();
                if options.iter().any(|(id, _)| id == &upper.to_string()) {
                    return vec![upper.to_string()];
                }
            }
            Vec::new()
        }
        Kind::TrueFalse => {
            let folded = fold_vi(line);
            // Dạng "Đúng, Sai, Đúng, Sai" hoặc "1 0 1 0".
            let tokens: Vec<&str> = folded
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .filter(|t| !t.is_empty())
                .collect();
            if tokens.len() == options.len()
                && tokens.iter().all(|t| {
                    matches!(
                        *t,
                        "1" | "0" | "dung" | "sai" | "d" | "s" | "true" | "false"
                    )
                })
            {
                return tokens
                    .iter()
                    .map(|t| {
                        if matches!(*t, "1" | "dung" | "d" | "true") {
                            "1".to_string()
                        } else {
                            "0".to_string()
                        }
                    })
                    .collect();
            }
            // Dạng liệt kê ý đúng: "a, c" / "a c".
            let true_ids: Vec<String> = tokens
                .iter()
                .filter(|t| t.len() == 1)
                .map(|t| t.to_ascii_lowercase())
                .filter(|t| options.iter().any(|(id, _)| id == t))
                .collect();
            if !true_ids.is_empty() {
                return options
                    .iter()
                    .map(|(id, _)| {
                        if true_ids.contains(id) {
                            "1".to_string()
                        } else {
                            "0".to_string()
                        }
                    })
                    .collect();
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn finalize_builder(index: usize, builder: Builder) -> Question {
    let raw_text = builder.text_parts.join("\n");
    let (text_with_blanks, blanks) = extract_blanks(&raw_text);
    let has_options = !builder.options.is_empty();
    let first_uppercase = builder
        .options
        .first()
        .is_some_and(|(letter, _, _)| letter.is_ascii_uppercase());
    let kind = builder.kind.unwrap_or(if has_options && first_uppercase {
        Kind::Mcq
    } else if has_options {
        Kind::TrueFalse
    } else if !blanks.is_empty() {
        Kind::Fill
    } else {
        Kind::Essay
    });

    // Chuẩn hóa mã phương án theo loại câu: trắc nghiệm A/B/C…, Đúng/Sai a/b/c…
    let options: Vec<(String, String)> = builder
        .options
        .iter()
        .map(|(letter, text, _)| {
            let id = match kind {
                Kind::TrueFalse => letter.to_ascii_lowercase().to_string(),
                _ => letter.to_ascii_uppercase().to_string(),
            };
            (id, text.trim().to_string())
        })
        .collect();

    let correct = match kind {
        Kind::Mcq => {
            let marked: Vec<String> = builder
                .options
                .iter()
                .filter(|(_, _, marked)| *marked)
                .map(|(letter, _, _)| letter.to_ascii_uppercase().to_string())
                .collect();
            if !marked.is_empty() {
                marked
            } else if let Some(line) = &builder.answer_line {
                correct_from_answer_line(kind, &options, line)
            } else {
                Vec::new()
            }
        }
        Kind::TrueFalse => {
            let any_marked = builder.options.iter().any(|(_, _, marked)| *marked);
            if any_marked {
                builder
                    .options
                    .iter()
                    .map(|(_, _, marked)| if *marked { "1" } else { "0" }.to_string())
                    .collect()
            } else if let Some(line) = &builder.answer_line {
                correct_from_answer_line(kind, &options, line)
            } else {
                // Chưa đánh dấu ý đúng nào: để rỗng cho validate báo thiếu
                // đáp án, thay vì ngầm coi mọi ý đều sai.
                Vec::new()
            }
        }
        Kind::Fill => {
            if !blanks.is_empty() {
                blanks
            } else if let Some(line) = &builder.answer_line {
                vec![line.trim().to_string()]
            } else {
                Vec::new()
            }
        }
        Kind::Essay => {
            let hint = builder.hint_parts.join("\n").trim().to_string();
            if !hint.is_empty() {
                vec![hint]
            } else if let Some(line) = &builder.answer_line {
                vec![line.trim().to_string()]
            } else {
                Vec::new()
            }
        }
    };

    Question {
        id: format!("q{}", index + 1),
        kind,
        text: text_with_blanks.trim().to_string(),
        options,
        correct,
        points_milli: builder.points_milli.unwrap_or(0),
    }
}

/// Chia điểm mặc định: câu chưa ghi điểm chia đều phần còn lại của tổng
/// 10 điểm (sau khi trừ điểm các câu đã ghi), làm tròn từng câu, câu chưa
/// ghi điểm cuối cùng bù phần dư để tổng đúng 10 000 milli. Nếu mọi câu đã
/// ghi điểm thì giữ nguyên. Nếu điểm đã ghi vượt tổng, câu chưa ghi nhận 0
/// và validate sẽ báo lỗi điểm.
fn assign_default_points(questions: &mut [Question], explicit: &[bool]) {
    let unspecified: Vec<usize> = (0..questions.len()).filter(|i| !explicit[*i]).collect();
    if unspecified.is_empty() || questions.is_empty() {
        return;
    }
    let explicit_total: i64 = questions
        .iter()
        .zip(explicit)
        .filter(|(_, e)| **e)
        .map(|(q, _)| q.points_milli)
        .sum();
    let remaining = DEFAULT_TOTAL_MILLI - explicit_total;
    let n = unspecified.len() as i64;
    if remaining <= 0 {
        for i in unspecified {
            questions[i].points_milli = 0;
        }
        return;
    }
    // Làm tròn remaining/n tới milli gần nhất.
    let base = ((remaining * 2 + n) / (2 * n)).max(1);
    let last = *unspecified.last().unwrap();
    for i in &unspecified {
        questions[*i].points_milli = base;
    }
    questions[last].points_milli = remaining - base * (n - 1);
}

/// Phân tích văn bản đề giáo viên dán vào thành `Exam`.
///
/// Định dạng hỗ trợ (thẻ loại câu và điểm đều tùy chọn):
/// ```text
/// [MCQ|diem=0.5] Câu 1: Thủ đô của Việt Nam là?
/// A. Huế  B. Đà Nẵng  *C. Hà Nội  D. Cần Thơ
///
/// Câu 2: ROM là bộ nhớ chỉ đọc.
/// *a) ROM không mất dữ liệu khi tắt máy.  b) ROM ghi được tùy ý.
///
/// [DIEN] Câu 3: Bộ nhớ chỉ đọc viết tắt là [[ROM|Read Only Memory]].
///
/// [TL|diem=2] Câu 4: Trình bày vai trò của hệ điều hành.
/// Gợi ý: Quản lý phần cứng, chạy chương trình…
/// ```
/// Câu không gắn thẻ được suy loại: có phương án `A.`–`D.` là trắc nghiệm,
/// có ý `a)`–`d)` là Đúng/Sai, có `[[...]]` là điền khuyết, còn lại tự luận.
/// Dấu `*` trước phương án/ý đánh dấu đáp án đúng/ý đúng; cũng chấp nhận
/// dòng `Đáp án: C` thay cho dấu `*`. Điểm mặc định chia đều tổng 10 điểm.
///
/// Trả `Err` kèm mọi lỗi tiếng Việt tìm được (thiếu đáp án, thiếu phương
/// án…) để giáo viên sửa một lượt, thay vì dừng ở lỗi đầu tiên.
pub fn parse_exam_text(
    id: &str,
    title: &str,
    subject: &str,
    grade: &str,
    text: &str,
) -> Result<Exam, Vec<String>> {
    let mut errors: Vec<String> = Vec::new();
    let mut builders: Vec<Builder> = Vec::new();

    // Nếu toàn văn bản không có mốc Câu/thẻ nào, coi cả đoạn là một câu
    // (ví dụ giáo viên dán một câu điền khuyết). Nếu có mốc, phần chữ trước
    // câu đầu tiên (tiêu đề, hướng dẫn chung) được bỏ qua.
    let has_marker = text.lines().any(|line| {
        let trimmed = line.trim();
        parse_tag(trimmed).is_some() || parse_question_marker(trimmed).is_some()
    });
    if !has_marker && !text.trim().is_empty() {
        builders.push(Builder::default());
    }

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Thẻ loại câu mở câu mới; phần còn lại có thể chứa "Câu n:".
        if let Some((kind, points, rest, tag_error)) = parse_tag(line) {
            if let Some(e) = tag_error {
                errors.push(e);
            }
            let mut builder = Builder {
                kind: Some(kind),
                points_milli: points,
                ..Builder::default()
            };
            let rest = match parse_question_marker(rest) {
                Some((marker_points, after)) => {
                    if builder.points_milli.is_none() {
                        builder.points_milli = marker_points;
                    }
                    after
                }
                None => rest,
            };
            builders.push(builder);
            if !rest.is_empty() {
                process_content_line(builders.last_mut().unwrap(), rest);
            }
            continue;
        }
        // Mốc "Câu n:" mở câu mới.
        if let Some((points, rest)) = parse_question_marker(line) {
            builders.push(Builder {
                points_milli: points,
                ..Builder::default()
            });
            if !rest.is_empty() {
                process_content_line(builders.last_mut().unwrap(), rest);
            }
            continue;
        }
        if let Some(builder) = builders.last_mut() {
            process_content_line(builder, line);
        }
        // Chưa có câu nào: chữ dẫn nhập trước Câu 1, bỏ qua.
    }

    if builders.is_empty() {
        errors.push(
            "Đề chưa có câu hỏi nào. Hãy bắt đầu mỗi câu bằng \"Câu 1:\", \"Câu 2:\"…".to_string(),
        );
        return Err(errors);
    }

    let explicit: Vec<bool> = builders.iter().map(|b| b.points_milli.is_some()).collect();
    let mut questions: Vec<Question> = builders
        .into_iter()
        .enumerate()
        .map(|(i, b)| finalize_builder(i, b))
        .collect();
    assign_default_points(&mut questions, &explicit);

    let exam = Exam {
        id: id.trim().to_string(),
        title: title.trim().to_string(),
        subject: subject.trim().to_string(),
        grade: grade.trim().to_string(),
        questions,
    };
    errors.extend(validate_exam(&exam));
    if errors.is_empty() {
        Ok(exam)
    } else {
        Err(errors)
    }
}

/// Xử lý một dòng nội dung trong câu đang xây: dòng gợi ý/đáp án, tách
/// phương án trên cùng dòng, hoặc chữ tiếp nối.
fn process_content_line(builder: &mut Builder, line: &str) {
    if let Some(hint) = keyword_line(
        line,
        &["goi y", "huong dan cham", "dap an goi y", "goi y dap an"],
    ) {
        builder.in_hint = true;
        if !hint.is_empty() {
            builder.hint_parts.push(hint.to_string());
        }
        return;
    }
    if let Some(answer) = keyword_line(line, &["dap an", "dap an dung"]) {
        builder.in_hint = false;
        builder.answer_line = Some(answer.to_string());
        return;
    }
    if builder.in_hint {
        builder.push_text_line(line);
        return;
    }
    // Câu tự luận/điền khuyết đã gắn thẻ: không tách phương án, tránh hiểu
    // nhầm "a) ..." trong nội dung bài làm mẫu thành ý Đúng/Sai.
    if matches!(builder.kind, Some(Kind::Essay) | Some(Kind::Fill)) {
        builder.push_text_line(line);
        return;
    }
    let (prefix, options) = split_options(line, &builder.options);
    if options.is_empty() {
        builder.push_text_line(line);
        return;
    }
    if !prefix.is_empty() {
        // Chữ trước phương án đầu tiên là nội dung câu hỏi; nếu đã có
        // phương án từ dòng trước, chữ này nối vào phương án cuối.
        builder.push_text_line(&prefix);
    }
    builder.options.extend(options);
}

// ---------------------------------------------------------------------------
// Kiểm tra tính hợp lệ
// ---------------------------------------------------------------------------

/// Kiểm tra đề, trả danh sách lỗi tiếng Việt (rỗng = hợp lệ). Kiểm tra:
/// thiếu câu, thiếu nội dung câu, thiếu/trùng phương án, thiếu đáp án,
/// đáp án không khớp phương án, điểm không dương, trùng mã câu.
pub fn validate_exam(exam: &Exam) -> Vec<String> {
    let mut errors = Vec::new();
    if exam.questions.is_empty() {
        errors.push("Đề chưa có câu hỏi nào.".to_string());
        return errors;
    }
    let mut seen_ids: Vec<&str> = Vec::new();
    for (idx, q) in exam.questions.iter().enumerate() {
        let label = format!("Câu {} ({})", idx + 1, q.kind.label_vi());
        if q.id.trim().is_empty() {
            errors.push(format!("{label}: thiếu mã câu hỏi."));
        } else if seen_ids.contains(&q.id.as_str()) {
            errors.push(format!("{label}: mã câu \"{}\" bị trùng.", q.id));
        } else {
            seen_ids.push(q.id.as_str());
        }
        if q.text.trim().is_empty() {
            errors.push(format!("{label}: thiếu nội dung câu hỏi."));
        }
        if q.points_milli <= 0 {
            errors.push(format!(
                "{label}: điểm phải lớn hơn 0 (hiện là {} milli).",
                q.points_milli
            ));
        }
        // Trùng mã/nội dung phương án.
        for (i, (opt_id, opt_text)) in q.options.iter().enumerate() {
            if opt_text.trim().is_empty() {
                errors.push(format!("{label}: phương án {opt_id} thiếu nội dung."));
            }
            for (other_id, other_text) in &q.options[..i] {
                if other_id == opt_id {
                    errors.push(format!("{label}: mã phương án \"{opt_id}\" bị trùng."));
                }
                if normalize_fill(other_text) == normalize_fill(opt_text)
                    && !opt_text.trim().is_empty()
                {
                    errors.push(format!(
                        "{label}: phương án {other_id} và {opt_id} có nội dung trùng nhau."
                    ));
                }
            }
        }
        match q.kind {
            Kind::Mcq => {
                if q.options.len() < 2 {
                    errors.push(format!(
                        "{label}: câu trắc nghiệm cần ít nhất 2 phương án (hiện có {}).",
                        q.options.len()
                    ));
                }
                if q.correct.is_empty() {
                    errors.push(format!(
                        "{label}: chưa đánh dấu đáp án đúng (đặt dấu * trước phương án đúng, ví dụ *C.)."
                    ));
                } else if q.correct.len() > 1 {
                    errors.push(format!(
                        "{label}: câu trắc nghiệm chỉ có một đáp án đúng nhưng đang đánh dấu {}.",
                        q.correct.len()
                    ));
                } else if !q.options.iter().any(|(id, _)| id == &q.correct[0]) {
                    errors.push(format!(
                        "{label}: đáp án \"{}\" không khớp phương án nào.",
                        q.correct[0]
                    ));
                }
            }
            Kind::TrueFalse => {
                if q.options.is_empty() {
                    errors.push(format!("{label}: chưa có ý Đúng/Sai nào (a), b), c), d))."));
                }
                if q.correct.is_empty() {
                    errors.push(format!(
                        "{label}: chưa đánh dấu ý đúng (đặt dấu * trước ý đúng, ví dụ *a))."
                    ));
                } else if q.correct.len() != q.options.len() {
                    errors.push(format!(
                        "{label}: số đáp án Đúng/Sai ({}) không bằng số ý ({}).",
                        q.correct.len(),
                        q.options.len()
                    ));
                } else if q.correct.iter().any(|c| c != "1" && c != "0") {
                    errors.push(format!(
                        "{label}: đáp án Đúng/Sai phải là \"1\" (đúng) hoặc \"0\" (sai) cho từng ý."
                    ));
                }
            }
            Kind::Fill => {
                if q.correct.is_empty() {
                    errors.push(format!(
                        "{label}: chưa có đáp án điền khuyết (viết đáp án trong [[...]], ví dụ [[ROM]])."
                    ));
                }
                for (i, blank) in q.correct.iter().enumerate() {
                    if blank.split('|').all(|alt| alt.trim().is_empty()) {
                        errors.push(format!("{label}: chỗ trống {} thiếu đáp án.", i + 1));
                    }
                }
            }
            Kind::Essay => {
                // Gợi ý chấm là tùy chọn; tự luận không bắt buộc đáp án.
            }
        }
    }
    errors
}

// ---------------------------------------------------------------------------
// Lưu trữ (có đáp án) và bài làm
// ---------------------------------------------------------------------------

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_field(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => return Err(format!("Ký tự thoát không hợp lệ: \\{other}")),
            None => return Err("Chuỗi kết thúc bằng dấu \\ dang dở".to_string()),
        }
    }
    Ok(out)
}

/// Lưu đề kèm đáp án thành văn bản dòng/tab (escape `\\`, tab, xuống dòng)
/// để ghi tệp/cơ sở dữ liệu phía giáo viên. Không bao giờ gửi chuỗi này
/// xuống máy học sinh — học sinh nhận `student_payload_json`.
pub fn serialize_exam(exam: &Exam) -> String {
    let mut out = String::from("QLPM-EXAM\t1\n");
    out.push_str(&format!(
        "exam\t{}\t{}\t{}\t{}\n",
        escape_field(&exam.id),
        escape_field(&exam.title),
        escape_field(&exam.subject),
        escape_field(&exam.grade),
    ));
    for q in &exam.questions {
        let mut fields: Vec<String> = vec![
            "q".to_string(),
            escape_field(&q.id),
            q.kind.code().to_string(),
            q.points_milli.to_string(),
            escape_field(&q.text),
            q.options.len().to_string(),
        ];
        for (opt_id, opt_text) in &q.options {
            fields.push(escape_field(opt_id));
            fields.push(escape_field(opt_text));
        }
        fields.push(q.correct.len().to_string());
        for c in &q.correct {
            fields.push(escape_field(c));
        }
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}

/// Đọc lại đề từ `serialize_exam`. Chỉ kiểm tra cấu trúc; dùng
/// `validate_exam` để kiểm tra nội dung.
pub fn deserialize_exam(s: &str) -> Result<Exam, String> {
    let mut lines = s.lines();
    match lines.next() {
        Some("QLPM-EXAM\t1") => {}
        _ => return Err("Dữ liệu đề không đúng định dạng QLPM-EXAM phiên bản 1".to_string()),
    }
    let header = lines
        .next()
        .ok_or_else(|| "Dữ liệu đề thiếu dòng thông tin đề".to_string())?;
    let hf: Vec<&str> = header.split('\t').collect();
    if hf.len() != 5 || hf[0] != "exam" {
        return Err("Dòng thông tin đề không hợp lệ".to_string());
    }
    let mut exam = Exam {
        id: unescape_field(hf[1])?,
        title: unescape_field(hf[2])?,
        subject: unescape_field(hf[3])?,
        grade: unescape_field(hf[4])?,
        questions: Vec::new(),
    };
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 || f[0] != "q" {
            return Err(format!("Dòng câu hỏi không hợp lệ: {line}"));
        }
        let kind =
            Kind::from_code(f[2]).ok_or_else(|| format!("Loại câu hỏi không hợp lệ: {}", f[2]))?;
        let points_milli: i64 = f[3]
            .parse()
            .map_err(|_| format!("Điểm câu hỏi không hợp lệ: {}", f[3]))?;
        let option_count: usize = f[5]
            .parse()
            .map_err(|_| "Số phương án không hợp lệ".to_string())?;
        let correct_at = 6 + option_count * 2;
        if f.len() <= correct_at {
            return Err("Dòng câu hỏi thiếu phần đáp án".to_string());
        }
        let correct_count: usize = f[correct_at]
            .parse()
            .map_err(|_| "Số đáp án không hợp lệ".to_string())?;
        if f.len() != correct_at + 1 + correct_count {
            return Err(
                "Dòng câu hỏi thừa/thiếu trường so với số phương án/đáp án đã khai".to_string(),
            );
        }
        let mut options = Vec::with_capacity(option_count);
        for i in 0..option_count {
            options.push((unescape_field(f[6 + i * 2])?, unescape_field(f[7 + i * 2])?));
        }
        let mut correct = Vec::with_capacity(correct_count);
        for i in 0..correct_count {
            correct.push(unescape_field(f[correct_at + 1 + i])?);
        }
        exam.questions.push(Question {
            id: unescape_field(f[1])?,
            kind,
            text: unescape_field(f[4])?,
            options,
            correct,
            points_milli,
        });
    }
    Ok(exam)
}

/// Mã hóa bài làm học sinh thành văn bản dòng/tab (cùng cách escape với đề)
/// để gửi trong `ExamAnswer.answers` và lưu phía giáo viên.
pub fn encode_answers(answers: &[Answer]) -> String {
    let mut out = String::from("QLPM-ANSWERS\t1\n");
    for a in answers {
        let mut fields: Vec<String> = vec![
            "a".to_string(),
            escape_field(&a.qid),
            a.values.len().to_string(),
        ];
        for v in &a.values {
            fields.push(escape_field(v));
        }
        fields.push(escape_field(&a.text));
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}

/// Đọc lại bài làm từ `encode_answers`. Cũng chấp nhận định dạng gọn phía
/// giao diện học sinh gửi trực tiếp (không dòng tiêu đề): mỗi câu một dòng
/// `qid<TAB>values nối bằng dấu phẩy<TAB>text đã escape`, trong đó câu
/// Đúng/Sai dùng values dạng `a:D`/`b:S` và câu điền nhiều chỗ trống dùng
/// `1=<giá trị>` — `grade` hiểu cả hai dạng values này.
pub fn decode_answers(s: &str) -> Result<Vec<Answer>, String> {
    if s.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut lines = s.lines();
    match lines.next() {
        Some("QLPM-ANSWERS\t1") => {}
        Some(first) if !first.starts_with("QLPM-ANSWERS") => {
            // Định dạng gọn của giao diện học sinh.
            let mut answers = Vec::new();
            for line in std::iter::once(first).chain(lines) {
                if line.is_empty() {
                    continue;
                }
                let f: Vec<&str> = line.split('\t').collect();
                if f.len() != 3 || f[0].trim().is_empty() {
                    return Err(format!("Dòng bài làm không hợp lệ: {line}"));
                }
                let values = if f[1].is_empty() {
                    Vec::new()
                } else {
                    f[1].split(',').map(|v| v.to_string()).collect()
                };
                answers.push(Answer {
                    qid: f[0].to_string(),
                    values,
                    text: unescape_field(f[2])?,
                });
            }
            return Ok(answers);
        }
        _ => {
            return Err("Dữ liệu bài làm không đúng định dạng QLPM-ANSWERS phiên bản 1".to_string())
        }
    }
    let mut answers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 || f[0] != "a" {
            return Err(format!("Dòng bài làm không hợp lệ: {line}"));
        }
        let value_count: usize = f[2]
            .parse()
            .map_err(|_| "Số giá trị bài làm không hợp lệ".to_string())?;
        if f.len() != 3 + value_count + 1 {
            return Err("Dòng bài làm thừa/thiếu trường so với số giá trị đã khai".to_string());
        }
        let mut values = Vec::with_capacity(value_count);
        for i in 0..value_count {
            values.push(unescape_field(f[3 + i])?);
        }
        answers.push(Answer {
            qid: unescape_field(f[1])?,
            values,
            text: unescape_field(f[3 + value_count])?,
        });
    }
    Ok(answers)
}

// ---------------------------------------------------------------------------
// Payload JSON cho học sinh (không đáp án)
// ---------------------------------------------------------------------------

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Bộ sinh số giả ngẫu nhiên xorshift64* — đủ để đảo đề xác định theo seed,
/// không dùng cho mục đích bảo mật.
struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        // Seed 0 làm xorshift kẹt ở 0; thay bằng hằng số khác 0 cố định.
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Chỉ số trong `0..n` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

fn shuffled_indices(len: usize, rng: &mut XorShift64) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..len).collect();
    // Fisher–Yates.
    for i in (1..len).rev() {
        let j = rng.below(i + 1);
        idx.swap(i, j);
    }
    idx
}

/// Tạo payload JSON gửi xuống máy học sinh: **không** chứa đáp án đúng, gợi
/// ý chấm hay đáp án điền khuyết (chỗ trống `[[...]]` trong nội dung cũng bị
/// thay bằng `____`). Câu hỏi và phương án được đảo xác định theo `seed`
/// (cùng seed → cùng thứ tự, để khôi phục phiên làm bài). `prior` là bài
/// làm đã lưu trước đó (khôi phục khi học sinh vào lại); với câu Đúng/Sai,
/// `values` trong payload được sắp theo thứ tự ý hiển thị sau khi đảo.
///
/// Cấu trúc:
/// ```json
/// {"exam_id":"…","title":"…","subject":"…","grade":"…","questions":[
///   {"id":"q1","kind":"mcq","text":"…","points_milli":500,
///    "options":[{"id":"C","text":"…"}],
///    "answer":{"values":["C"],"text":""}}]}
/// ```
pub fn student_payload_json(exam: &Exam, seed: u64, prior: &[Answer]) -> String {
    let mut rng = XorShift64::new(seed);
    let question_order = shuffled_indices(exam.questions.len(), &mut rng);

    let mut out = String::new();
    out.push_str("{\"exam_id\":");
    out.push_str(&json_escape(&exam.id));
    out.push_str(",\"title\":");
    out.push_str(&json_escape(&exam.title));
    out.push_str(",\"subject\":");
    out.push_str(&json_escape(&exam.subject));
    out.push_str(",\"grade\":");
    out.push_str(&json_escape(&exam.grade));
    out.push_str(",\"questions\":[");

    for (pos, &qi) in question_order.iter().enumerate() {
        let q = &exam.questions[qi];
        if pos > 0 {
            out.push(',');
        }
        // Câu điền khuyết không có phương án thật: payload mang các chỗ
        // trống làm "options" (id "1", "2", … theo thứ tự chỗ trống, không
        // đảo) để giao diện học sinh dựng đúng số ô nhập.
        let display_options: Vec<(String, String)> = if q.kind == Kind::Fill && q.options.is_empty()
        {
            (0..q.correct.len().max(1))
                .map(|i| ((i + 1).to_string(), format!("Chỗ trống {}", i + 1)))
                .collect()
        } else {
            q.options.clone()
        };
        let option_order = if matches!(q.kind, Kind::Mcq | Kind::TrueFalse) {
            shuffled_indices(display_options.len(), &mut rng)
        } else {
            (0..display_options.len()).collect()
        };
        // Bài làm trước đó: bản ghi cuối cùng cho câu này thắng.
        let prior_answer = prior.iter().rev().find(|a| a.qid == q.id);
        let (prior_values, prior_text): (Vec<String>, String) = match prior_answer {
            Some(a) => {
                let values = if q.kind == Kind::TrueFalse {
                    // values gốc song song thứ tự ý gốc → sắp lại theo thứ
                    // tự hiển thị; ý chưa trả lời để chuỗi rỗng.
                    option_order
                        .iter()
                        .map(|&oi| a.values.get(oi).cloned().unwrap_or_default())
                        .collect()
                } else {
                    a.values.clone()
                };
                (values, a.text.clone())
            }
            None => (Vec::new(), String::new()),
        };

        out.push_str("{\"id\":");
        out.push_str(&json_escape(&q.id));
        out.push_str(",\"kind\":");
        out.push_str(&json_escape(q.kind.code()));
        out.push_str(",\"text\":");
        out.push_str(&json_escape(&blank_out(&q.text)));
        out.push_str(&format!(",\"points_milli\":{}", q.points_milli));
        out.push_str(",\"options\":[");
        for (opos, &oi) in option_order.iter().enumerate() {
            if opos > 0 {
                out.push(',');
            }
            let (opt_id, opt_text) = &display_options[oi];
            out.push_str("{\"id\":");
            out.push_str(&json_escape(opt_id));
            out.push_str(",\"text\":");
            out.push_str(&json_escape(&blank_out(opt_text)));
            out.push('}');
        }
        out.push_str("],\"answer\":{\"values\":[");
        for (vpos, v) in prior_values.iter().enumerate() {
            if vpos > 0 {
                out.push(',');
            }
            out.push_str(&json_escape(v));
        }
        out.push_str("],\"text\":");
        out.push_str(&json_escape(&prior_text));
        out.push_str("}}");
    }
    // Bài làm trước ở cấp trên cùng, dạng giao diện học sinh khôi phục trực
    // tiếp: Đúng/Sai gắn mã ý ("a:D"), điền nhiều chỗ trống gắn số chỗ
    // ("1=<giá trị mã hóa phần trăm>"), điền một chỗ nằm trong text.
    out.push_str("],\"prior\":[");
    let mut first_prior = true;
    for q in &exam.questions {
        let Some(a) = prior.iter().rev().find(|a| a.qid == q.id) else {
            continue;
        };
        if !first_prior {
            out.push(',');
        }
        first_prior = false;
        let (values, text): (Vec<String>, String) = match q.kind {
            Kind::TrueFalse => {
                let given = true_false_given(q, Some(a));
                let values = q
                    .options
                    .iter()
                    .zip(&given)
                    .filter_map(|((opt_id, _), g)| {
                        g.map(|g| format!("{opt_id}:{}", if g { "D" } else { "S" }))
                    })
                    .collect();
                (values, String::new())
            }
            Kind::Fill => {
                let given = fill_given(q, Some(a));
                if q.correct.len() <= 1 {
                    (
                        Vec::new(),
                        given.into_iter().next().unwrap_or_else(|| a.text.clone()),
                    )
                } else {
                    (
                        given
                            .iter()
                            .enumerate()
                            .map(|(i, v)| format!("{}={}", i + 1, pct_encode(v)))
                            .collect(),
                        String::new(),
                    )
                }
            }
            _ => (a.values.clone(), a.text.clone()),
        };
        out.push_str("{\"qid\":");
        out.push_str(&json_escape(&q.id));
        out.push_str(",\"values\":[");
        for (vpos, v) in values.iter().enumerate() {
            if vpos > 0 {
                out.push(',');
            }
            out.push_str(&json_escape(v));
        }
        out.push_str("],\"text\":");
        out.push_str(&json_escape(&text));
        out.push('}');
    }
    out.push_str("]}");
    out
}

// ---------------------------------------------------------------------------
// Chấm tự động
// ---------------------------------------------------------------------------

/// Chuẩn hóa đáp án điền khuyết để so khớp: bỏ khoảng trắng thừa (gộp nhiều
/// khoảng trắng thành một), không phân biệt hoa/thường, dấu phẩy thập phân
/// thành dấu chấm (`3,14` = `3.14`, kể cả `3,140`), bỏ khoảng trắng quanh
/// dấu câu đơn giản. Dấu tiếng Việt vẫn phân biệt.
pub fn normalize_fill(s: &str) -> String {
    let lowered: String = s.trim().chars().flat_map(char::to_lowercase).collect();
    // Gộp khoảng trắng.
    let mut collapsed = String::with_capacity(lowered.len());
    let mut last_was_space = false;
    for c in lowered.chars() {
        if c.is_whitespace() {
            if !last_was_space && !collapsed.is_empty() {
                collapsed.push(' ');
            }
            last_was_space = true;
        } else {
            collapsed.push(c);
            last_was_space = false;
        }
    }
    let collapsed = collapsed.trim().to_string();
    // Dấu phẩy thập phân giữa hai chữ số → dấu chấm.
    let chars: Vec<char> = collapsed.chars().collect();
    let mut normalized = String::with_capacity(collapsed.len());
    for (i, c) in chars.iter().enumerate() {
        if *c == ','
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
        {
            normalized.push('.');
        } else {
            normalized.push(*c);
        }
    }
    // Toàn chuỗi là một số thập phân: bỏ số 0 thừa ở cuối phần thập phân
    // và dấu chấm thừa ("3.140" → "3.14", "3." → "3", ".5" → "0.5").
    if let Some(canonical) = canonical_decimal(&normalized) {
        return canonical;
    }
    normalized
}

fn canonical_decimal(s: &str) -> Option<String> {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s.strip_prefix('+').unwrap_or(s)),
    };
    if rest.is_empty() || rest.matches('.').count() > 1 {
        return None;
    }
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, f),
        None => (rest, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_digit())
        || !frac_part.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let int_trimmed = int_part.trim_start_matches('0');
    let int_out = if int_trimmed.is_empty() {
        "0"
    } else {
        int_trimmed
    };
    let frac_trimmed = frac_part.trim_end_matches('0');
    // "-0" và "+0" đều là 0.
    let sign_out = if int_out == "0" && frac_trimmed.is_empty() {
        ""
    } else {
        sign
    };
    if frac_trimmed.is_empty() {
        Some(format!("{sign_out}{int_out}"))
    } else {
        Some(format!("{sign_out}{int_out}.{frac_trimmed}"))
    }
}

fn parse_true_false_value(v: &str) -> Option<bool> {
    match fold_vi(v.trim()).as_str() {
        "1" | "true" | "dung" | "d" | "t" => Some(true),
        "0" | "false" | "sai" | "s" | "f" => Some(false),
        _ => None,
    }
}

/// Giải mã phần trăm tối thiểu phía giao diện học sinh dùng trong values
/// điền khuyết (`%25`, `%2C`, `%09`, `%0A`).
fn pct_decode(s: &str) -> String {
    s.replace("%09", "\t")
        .replace("%0A", "\n")
        .replace("%0a", "\n")
        .replace("%2C", ",")
        .replace("%2c", ",")
        .replace("%25", "%")
}

fn pct_encode(s: &str) -> String {
    s.replace('%', "%25")
        .replace(',', "%2C")
        .replace('\t', "%09")
        .replace("\r\n", "%0A")
        .replace('\n', "%0A")
}

/// Chuẩn hóa bài làm Đúng/Sai về dãy song song với `options` gốc. Chấp
/// nhận cả values song song `"1"`/`"0"` lẫn dạng gắn mã ý `a:D`/`b:S`
/// (thứ tự ý đã đảo trên màn hình học sinh vẫn chấm đúng theo mã).
fn true_false_given(q: &Question, answer: Option<&Answer>) -> Vec<Option<bool>> {
    let mut given = vec![None; q.options.len().max(q.correct.len())];
    let Some(answer) = answer else { return given };
    for (i, value) in answer.values.iter().enumerate() {
        let value = value.trim();
        let prefixed = value.split_once([':', '=']).and_then(|(id, rest)| {
            q.options
                .iter()
                .position(|(opt_id, _)| opt_id.eq_ignore_ascii_case(id.trim()))
                .map(|idx| (idx, rest))
        });
        match prefixed {
            Some((idx, rest)) => given[idx] = parse_true_false_value(rest),
            None => {
                if i < given.len() {
                    given[i] = parse_true_false_value(value);
                }
            }
        }
    }
    given
}

/// Chuẩn hóa bài làm điền khuyết về danh sách theo thứ tự chỗ trống. Chấp
/// nhận values thuần, values gắn số chỗ trống `1=<giá trị>` (giá trị mã
/// hóa phần trăm), hoặc một chỗ trống nằm trong `text`.
fn fill_given(q: &Question, answer: Option<&Answer>) -> Vec<String> {
    let Some(answer) = answer else {
        return Vec::new();
    };
    let n = q.correct.len();
    let indexed: Vec<(usize, String)> = answer
        .values
        .iter()
        .filter_map(|v| {
            let (idx, rest) = v.split_once('=')?;
            let idx: usize = idx.trim().parse().ok()?;
            if (1..=n.max(1)).contains(&idx) {
                Some((idx - 1, pct_decode(rest)))
            } else {
                None
            }
        })
        .collect();
    if !indexed.is_empty() && indexed.len() == answer.values.len() {
        let mut out = vec![String::new(); n];
        for (idx, value) in indexed {
            if idx < n {
                out[idx] = value;
            }
        }
        return out;
    }
    if !answer.values.is_empty() {
        return answer.values.clone();
    }
    if !answer.text.trim().is_empty() {
        if n <= 1 {
            return vec![answer.text.clone()];
        }
        return answer.text.lines().map(|l| l.to_string()).collect();
    }
    Vec::new()
}

/// Chấm tự động phần khách quan. Trắc nghiệm đúng trọn câu mới có điểm;
/// Đúng/Sai và điền khuyết chia đều điểm cho từng ý/chỗ trống (đúng hết
/// được trọn điểm câu); tự luận để chờ giáo viên chấm (`pending_essay`).
/// Bài làm trùng `qid`: bản cuối thắng. Câu không có bài làm: 0 điểm.
pub fn grade(exam: &Exam, answers: &[Answer]) -> Grade {
    let mut result = Grade {
        auto_milli: 0,
        max_milli: exam.questions.iter().map(|q| q.points_milli).sum(),
        pending_essay: 0,
        per_question: Vec::with_capacity(exam.questions.len()),
    };
    for q in &exam.questions {
        let answer = answers.iter().rev().find(|a| a.qid == q.id);
        let (earned, full) = match q.kind {
            Kind::Mcq => {
                let chosen: Vec<String> = answer
                    .map(|a| {
                        a.values
                            .iter()
                            .map(|v| v.trim().to_ascii_uppercase())
                            .filter(|v| !v.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let correct: Vec<String> = q
                    .correct
                    .iter()
                    .map(|c| c.trim().to_ascii_uppercase())
                    .collect();
                let ok = !correct.is_empty() && chosen == correct;
                (if ok { q.points_milli } else { 0 }, Some(ok))
            }
            Kind::TrueFalse => {
                let n = q.options.len().max(q.correct.len());
                if n == 0 {
                    (0, Some(false))
                } else {
                    let given = true_false_given(q, answer);
                    let mut right = 0i64;
                    for i in 0..n {
                        let expected = q.correct.get(i).and_then(|c| parse_true_false_value(c));
                        if expected.is_some() && expected == given[i] {
                            right += 1;
                        }
                    }
                    let earned = q.points_milli * right / n as i64;
                    (earned, Some(right == n as i64))
                }
            }
            Kind::Fill => {
                let n = q.correct.len();
                if n == 0 {
                    (0, Some(false))
                } else {
                    let given_values = fill_given(q, answer);
                    let mut right = 0i64;
                    for (i, blank) in q.correct.iter().enumerate() {
                        let given = given_values.get(i);
                        let ok = given.is_some_and(|g| {
                            let g = normalize_fill(g);
                            !g.is_empty() && blank.split('|').any(|alt| normalize_fill(alt) == g)
                        });
                        if ok {
                            right += 1;
                        }
                    }
                    let earned = q.points_milli * right / n as i64;
                    (earned, Some(right == n as i64))
                }
            }
            Kind::Essay => {
                let has_text = answer.is_some_and(|a| !a.text.trim().is_empty());
                if has_text {
                    result.pending_essay += 1;
                    (0, None)
                } else {
                    (0, Some(false))
                }
            }
        };
        result.auto_milli += earned;
        result
            .per_question
            .push((q.id.clone(), earned, q.points_milli, full));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
[MCQ|diem=0.5] Câu 1: Thủ đô của Việt Nam là?
A. Huế  B. Đà Nẵng  *C. Hà Nội  D. Cần Thơ

Câu 2: Xét các ý sau về ROM.
*a) ROM là bộ nhớ chỉ đọc.
b) ROM mất dữ liệu khi tắt máy.
*c) ROM chứa chương trình khởi động.
d) ROM ghi được tùy ý như RAM.

[DIEN] Câu 3: Bộ nhớ chỉ đọc viết tắt là [[ROM|Read Only Memory]], bộ nhớ truy cập ngẫu nhiên là [[RAM]].

[TL|diem=2] Câu 4: Trình bày vai trò của hệ điều hành.
Gợi ý: Quản lý phần cứng và chạy chương trình.
";

    #[test]
    fn parse_all_four_kinds_with_tags_and_inference() {
        let exam = parse_exam_text("de1", "Kiểm tra 15 phút", "Tin học", "7", SAMPLE).unwrap();
        assert_eq!(exam.questions.len(), 4);

        let q1 = &exam.questions[0];
        assert_eq!(q1.kind, Kind::Mcq);
        assert_eq!(q1.id, "q1");
        assert_eq!(q1.options.len(), 4);
        assert_eq!(q1.options[2], ("C".to_string(), "Hà Nội".to_string()));
        assert_eq!(q1.correct, vec!["C".to_string()]);
        assert_eq!(q1.points_milli, 500);

        // Không thẻ: có ý a)-d) → Đúng/Sai, correct song song "1"/"0".
        let q2 = &exam.questions[1];
        assert_eq!(q2.kind, Kind::TrueFalse);
        assert_eq!(q2.options.len(), 4);
        assert_eq!(q2.options[0].0, "a");
        assert_eq!(q2.correct, vec!["1", "0", "1", "0"]);

        let q3 = &exam.questions[2];
        assert_eq!(q3.kind, Kind::Fill);
        assert_eq!(q3.correct, vec!["ROM|Read Only Memory", "RAM"]);
        assert!(q3.text.contains("____"));
        assert!(!q3.text.contains("ROM|"));

        let q4 = &exam.questions[3];
        assert_eq!(q4.kind, Kind::Essay);
        assert_eq!(q4.correct, vec!["Quản lý phần cứng và chạy chương trình."]);
        assert_eq!(q4.points_milli, 2000);
    }

    #[test]
    fn parse_default_points_split_total_with_last_compensating() {
        // 3 câu không ghi điểm: 10000/3 làm tròn 3333, câu cuối bù 3334.
        let text = "\
Câu 1: Một?
A. x  *B. y
Câu 2: Hai?
A. x  *B. y
Câu 3: Ba?
A. x  *B. y
";
        let exam = parse_exam_text("d", "t", "s", "7", text).unwrap();
        let points: Vec<i64> = exam.questions.iter().map(|q| q.points_milli).collect();
        assert_eq!(points, vec![3333, 3333, 3334]);
        assert_eq!(points.iter().sum::<i64>(), 10_000);

        // Câu ghi điểm 2 điểm, hai câu còn lại chia đều 8 điểm còn lại.
        let text2 = "\
[TL|diem=2] Câu 1: Tự luận.
Câu 2: Hai?
A. x  *B. y
Câu 3: Ba?
A. x  *B. y
";
        let exam2 = parse_exam_text("d", "t", "s", "7", text2).unwrap();
        let points2: Vec<i64> = exam2.questions.iter().map(|q| q.points_milli).collect();
        assert_eq!(points2, vec![2000, 4000, 4000]);
    }

    #[test]
    fn parse_options_on_separate_lines_and_answer_line() {
        let text = "\
Câu 1: 2 + 2 = ?
A. 3
B. 4
C. 5
Đáp án: B
Câu 2: Điền số Pi làm tròn hai chữ số: [[3,14|3.14]]
";
        let exam = parse_exam_text("d", "t", "Toán", "7", text).unwrap();
        assert_eq!(exam.questions[0].kind, Kind::Mcq);
        assert_eq!(exam.questions[0].correct, vec!["B"]);
        // Không thẻ, có [[...]] → điền khuyết.
        assert_eq!(exam.questions[1].kind, Kind::Fill);
    }

    #[test]
    fn parse_reports_all_errors_in_vietnamese() {
        let text = "\
Câu 1: Thiếu đáp án?
A. x  B. y
Câu 2: Trùng phương án?
A. giống nhau  *B. giống nhau
[DIEN] Câu 3: Thiếu chỗ trống.
";
        let errors = parse_exam_text("d", "t", "s", "7", text).unwrap_err();
        assert!(
            errors.iter().any(|e| e.contains("chưa đánh dấu đáp án")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("trùng nhau")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("điền khuyết")),
            "{errors:?}"
        );

        assert!(parse_exam_text("d", "t", "s", "7", "  \n ").is_err());
        // Điểm ghi sai trong thẻ.
        let bad_points = "[MCQ|diem=abc] Câu 1: Hỏi?\nA. x  *B. y\n";
        let errors = parse_exam_text("d", "t", "s", "7", bad_points).unwrap_err();
        assert!(
            errors.iter().any(|e| e.contains("không hợp lệ")),
            "{errors:?}"
        );
    }

    #[test]
    fn validate_catches_missing_text_and_duplicate_ids() {
        let exam = Exam {
            id: "d".into(),
            title: "t".into(),
            subject: "s".into(),
            grade: "7".into(),
            questions: vec![
                Question {
                    id: "q1".into(),
                    kind: Kind::Essay,
                    text: "  ".into(),
                    options: vec![],
                    correct: vec![],
                    points_milli: 1000,
                },
                Question {
                    id: "q1".into(),
                    kind: Kind::Mcq,
                    text: "Hỏi?".into(),
                    options: vec![("A".into(), "x".into())],
                    correct: vec!["Z".into()],
                    points_milli: 0,
                },
            ],
        };
        let errors = validate_exam(&exam);
        assert!(
            errors.iter().any(|e| e.contains("thiếu nội dung")),
            "{errors:?}"
        );
        assert!(errors.iter().any(|e| e.contains("bị trùng")), "{errors:?}");
        assert!(
            errors.iter().any(|e| e.contains("ít nhất 2 phương án")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("không khớp phương án")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("điểm phải lớn hơn 0")),
            "{errors:?}"
        );
        assert!(validate_exam(&Exam {
            questions: vec![],
            ..exam.clone()
        })
        .iter()
        .any(|e| e.contains("chưa có câu hỏi")));
    }

    #[test]
    fn serialize_roundtrip_with_escapes() {
        let mut exam =
            parse_exam_text("de\t1", "Tiêu đề\n2 dòng", "Tin học", "7A9", SAMPLE).unwrap();
        exam.questions[3].text = "Đường dẫn C:\\bai\\tap\tvà\ndòng mới".into();
        exam.questions[3].correct = vec!["Gợi ý \\ có tab\tthật".into()];
        let stored = serialize_exam(&exam);
        let back = deserialize_exam(&stored).unwrap();
        assert_eq!(back, exam);
        assert!(deserialize_exam("rác").is_err());
        assert!(deserialize_exam("QLPM-EXAM\t1\n").is_err());
    }

    #[test]
    fn answers_roundtrip_with_escapes() {
        let answers = vec![
            Answer {
                qid: "q1".into(),
                values: vec!["C".into()],
                text: String::new(),
            },
            Answer {
                qid: "q4".into(),
                values: vec![],
                text: "Bài làm\ndòng 2\tcó \\ gạch".into(),
            },
        ];
        assert_eq!(decode_answers(&encode_answers(&answers)).unwrap(), answers);
        assert_eq!(decode_answers(&encode_answers(&[])).unwrap(), vec![]);
        assert!(decode_answers("QLPM-ANSWERS\t1\na\tq1\t2\tC\t\n").is_err());
    }

    #[test]
    fn student_payload_hides_answers_and_shuffles_deterministically() {
        let exam = parse_exam_text("de1", "Kiểm tra", "Tin học", "7", SAMPLE).unwrap();
        let prior = vec![
            Answer {
                qid: "q1".into(),
                values: vec!["C".into()],
                text: String::new(),
            },
            Answer {
                qid: "q2".into(),
                values: vec!["1".into(), "0".into(), "1".into(), "0".into()],
                text: String::new(),
            },
        ];
        let payload = student_payload_json(&exam, 42, &prior);
        // Không lộ đáp án/gợi ý.
        assert!(!payload.contains("correct"), "{payload}");
        assert!(!payload.contains("Read Only Memory"), "{payload}");
        assert!(!payload.contains("Quản lý phần cứng"), "{payload}");
        assert!(!payload.contains("[["), "{payload}");
        // Cùng seed → cùng payload (khôi phục phiên).
        assert_eq!(payload, student_payload_json(&exam, 42, &prior));
        // Bài làm trước được kèm theo.
        assert!(payload.contains("\"values\":[\"C\"]"), "{payload}");
        // Đủ 4 câu, thứ tự bị đảo so với đề gốc ở seed này hoặc phương án
        // bị đảo — ít nhất payload khác thứ tự gốc ở một trong hai mức.
        for qid in ["q1", "q2", "q3", "q4"] {
            assert!(payload.contains(&format!("\"id\":\"{qid}\"")), "{payload}");
        }
        let positions: Vec<usize> = ["q1", "q2", "q3", "q4"]
            .iter()
            .map(|qid| payload.find(&format!("\"id\":\"{qid}\"")).unwrap())
            .collect();
        let mut sorted = positions.clone();
        sorted.sort_unstable();
        assert_ne!(positions, sorted, "seed 42 phải đảo thứ tự câu: {payload}");
    }

    #[test]
    fn student_payload_json_escapes_special_chars() {
        let exam = Exam {
            id: "d\"1".into(),
            title: "Dòng 1\nDòng \"2\" \\ cuối".into(),
            subject: "Tin\thọc".into(),
            grade: "7".into(),
            questions: vec![Question {
                id: "q1".into(),
                kind: Kind::Essay,
                text: "Ký tự điều khiển \u{01} và \"ngoặc\"".into(),
                options: vec![],
                correct: vec!["gợi ý bí mật".into()],
                points_milli: 1000,
            }],
        };
        let payload = student_payload_json(&exam, 0, &[]);
        assert!(payload.contains("\\\""), "{payload}");
        assert!(payload.contains("\\n"), "{payload}");
        assert!(payload.contains("\\\\"), "{payload}");
        assert!(payload.contains("\\t"), "{payload}");
        assert!(payload.contains("\\u0001"), "{payload}");
        assert!(!payload.contains("gợi ý bí mật"), "{payload}");
        // Không còn ký tự điều khiển thô trong JSON.
        assert!(!payload.chars().any(|c| (c as u32) < 0x20), "{payload}");
    }

    #[test]
    fn grade_objective_partial_and_pending_essay() {
        let exam = parse_exam_text("de1", "Kiểm tra", "Tin học", "7", SAMPLE).unwrap();
        // q1 500 đúng; q2 đúng 3/4 ý; q3 đúng 1/2 chỗ (chấp nhận đáp án
        // thay thế, hoa thường/khoảng trắng); q4 có bài → chờ chấm.
        let q2_points = exam.questions[1].points_milli;
        let q3_points = exam.questions[2].points_milli;
        let answers = vec![
            Answer {
                qid: "q1".into(),
                values: vec!["c".into()],
                text: String::new(),
            },
            Answer {
                qid: "q2".into(),
                values: vec!["1".into(), "0".into(), "0".into(), "0".into()],
                text: String::new(),
            },
            Answer {
                qid: "q3".into(),
                values: vec!["  read   only MEMORY ".into(), "sai".into()],
                text: String::new(),
            },
            Answer {
                qid: "q4".into(),
                values: vec![],
                text: "Hệ điều hành quản lý…".into(),
            },
        ];
        let g = grade(&exam, &answers);
        assert_eq!(g.max_milli, 10_000);
        assert_eq!(g.pending_essay, 1);
        assert_eq!(g.per_question[0], ("q1".into(), 500, 500, Some(true)));
        assert_eq!(g.per_question[1].1, q2_points * 3 / 4);
        assert_eq!(g.per_question[1].3, Some(false));
        assert_eq!(g.per_question[2].1, q3_points / 2);
        assert_eq!(g.per_question[3], ("q4".into(), 0, 2000, None));
        assert_eq!(g.auto_milli, 500 + q2_points * 3 / 4 + q3_points / 2);

        // Bỏ trống hết: 0 điểm, tự luận trống không chờ chấm.
        let g0 = grade(&exam, &[]);
        assert_eq!(g0.auto_milli, 0);
        assert_eq!(g0.pending_essay, 0);
        assert_eq!(g0.per_question[3].3, Some(false));
    }

    #[test]
    fn student_side_answer_format_decodes_and_grades() {
        // Định dạng gọn giao diện học sinh gửi: qid<TAB>values<TAB>text,
        // Đúng/Sai gắn mã ý, điền khuyết gắn số chỗ trống.
        let exam = parse_exam_text("de1", "Kiểm tra", "Tin học", "7", SAMPLE).unwrap();
        let wire =
            "q1\tC\t\nq2\ta:D,b:S,c:D,d:S\t\nq3\t1=ROM,2=RAM\t\nq4\t\tBài làm tự luận\\ndòng 2\n";
        let answers = decode_answers(wire).unwrap();
        assert_eq!(answers.len(), 4);
        assert_eq!(answers[3].text, "Bài làm tự luận\ndòng 2");
        let g = grade(&exam, &answers);
        assert_eq!(g.per_question[0].3, Some(true));
        assert_eq!(g.per_question[1].3, Some(true));
        assert_eq!(g.per_question[2].3, Some(true));
        assert_eq!(g.pending_essay, 1);

        // Payload khôi phục: prior cấp trên cùng ở dạng giao diện đọc được,
        // câu điền 2 chỗ trống mang 2 options chỗ trống.
        let payload = student_payload_json(&exam, 42, &answers);
        assert!(payload.contains("\"prior\":["), "{payload}");
        assert!(payload.contains("\"a:D\""), "{payload}");
        assert!(payload.contains("\"1=ROM\""), "{payload}");
        assert!(payload.contains("Chỗ trống 2"), "{payload}");
        assert!(!payload.contains("Read Only Memory"), "{payload}");
    }

    #[test]
    fn normalize_fill_decimal_comma_case_and_spaces() {
        assert_eq!(normalize_fill("  3,14 "), "3.14");
        assert_eq!(normalize_fill("3.140"), normalize_fill("3,14"));
        assert_eq!(normalize_fill("Read   Only\tMemory"), "read only memory");
        assert_eq!(normalize_fill("HÀ NỘI"), "hà nội");
        // Dấu phẩy không phải thập phân thì giữ nguyên.
        assert_eq!(normalize_fill("a, b"), "a, b");
        assert_eq!(normalize_fill("-0,0"), "0");
    }
}
