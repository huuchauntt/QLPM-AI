//! Đề kiểm tra lý thuyết (exam đợt 1 + đợt 2): mô hình câu hỏi, phân tích văn bản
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
//! - `Multi` (đợt 2): nhiều mã phương án đúng, ví dụ `["A", "C"]`.
//! - `Matching` (đợt 2): `options` là cột trái (mã `"1"`, `"2"`, …),
//!   `right_options` là cột phải (mã `"a"`, `"b"`, …), `correct[i]` là mã
//!   cột phải đúng cho cột trái thứ `i`.
//!
//! Quy ước `Answer::values` (bản đã lưu/chấm phía giáo viên, mã gốc):
//! - `Mcq`: `["C"]` (mã phương án đã chọn).
//! - `TrueFalse`: song song với `options` **theo thứ tự gốc** (a, b, c, …),
//!   mỗi phần tử `"1"`/`"0"`.
//! - `Fill`: mỗi phần tử là nội dung điền vào một chỗ trống, theo thứ tự
//!   chỗ trống xuất hiện trong đề.
//! - `Essay`: `values` rỗng, bài làm nằm ở `Answer::text`.
//! - `Multi`: các mã phương án đã chọn, ví dụ `["A", "C"]`.
//! - `Matching`: `["1=a", "2=c"]` (mã trái = mã phải đã ghép).
//!
//! Trong payload gửi học sinh, mọi mã phương án/ý/cột trái/cột phải đều
//! được thay bằng token mờ theo seed riêng của học sinh (xem
//! [`option_token`], [`matching_token`]) để học sinh xem payload thô cũng
//! không suy ra mã gốc, thứ tự gốc hay đáp án; giao diện chỉ đánh chữ
//! A/B/C… theo vị trí hiển thị. Máy giáo viên dịch token về mã gốc bằng
//! [`translate_student_answers`] trước khi lưu/chấm — giá trị không phải
//! token đã phát (kể cả mã gốc gửi thẳng) bị vô hiệu hóa, không chấm đúng.

/// Loại câu hỏi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Kind {
    #[default]
    /// Trắc nghiệm một đáp án đúng (phương án A, B, C, D…).
    Mcq,
    /// Đúng/Sai từng ý (ý a, b, c, d…).
    TrueFalse,
    /// Điền khuyết.
    Fill,
    /// Tự luận (giáo viên chấm tay).
    Essay,
    /// Trắc nghiệm nhiều đáp án đúng (đợt 2).
    Multi,
    /// Ghép nối hai cột (đợt 2).
    Matching,
}

impl Kind {
    /// Mã ngắn dùng trong lưu trữ và payload JSON học sinh.
    pub fn code(self) -> &'static str {
        match self {
            Kind::Mcq => "mcq",
            Kind::TrueFalse => "true_false",
            Kind::Fill => "fill",
            Kind::Essay => "essay",
            Kind::Multi => "multi",
            Kind::Matching => "matching",
        }
    }

    fn from_code(code: &str) -> Option<Kind> {
        match code {
            "mcq" => Some(Kind::Mcq),
            "true_false" => Some(Kind::TrueFalse),
            "fill" => Some(Kind::Fill),
            "essay" => Some(Kind::Essay),
            "multi" => Some(Kind::Multi),
            "matching" => Some(Kind::Matching),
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
            Kind::Multi => "nhiều đáp án",
            Kind::Matching => "ghép nối",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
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
    /// Cột phải của câu ghép nối `(mã, nội dung)`; rỗng với loại khác.
    pub right_options: Vec<(String, String)>,
    /// Mã nhóm dùng chung đoạn văn/hình ảnh (`""` = không thuộc nhóm).
    pub group_id: String,
    /// Mã phần thi (`""` = đề cũ/chưa chia phần).
    pub section_id: String,
}

/// Một phần của đề, ví dụ Phần I trắc nghiệm 6 điểm, Phần II tự luận 4 điểm.
/// Khi đảo đề chỉ đảo trong từng phần; câu tự luận luôn ở cuối.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExamSection {
    pub id: String,
    pub title: String,
    pub points_milli: i64,
}

/// Nhóm câu dùng chung một đoạn văn/hình ảnh/dữ kiện (đợt 2). Khi đảo đề,
/// cả nhóm di chuyển như một khối, thứ tự câu trong nhóm giữ nguyên.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuestionGroup {
    pub id: String,
    pub text: String,
}

/// Ảnh nhúng trong đề (đợt 2, trích từ Word .docx). Nội dung câu/nhóm
/// tham chiếu ảnh bằng mốc `[[IMG:<id>]]` đúng vị trí hiển thị.
/// `data_b64` là base64 chuẩn của dữ liệu ảnh gốc.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExamImage {
    pub id: String,
    pub mime: String,
    pub data_b64: String,
}

/// Giới hạn ảnh an toàn: đủ cho hình minh họa đề, vẫn nằm trong trần
/// payload 2 MiB gửi học sinh (base64 phình ~4/3).
pub const MAX_EXAM_IMAGES: usize = 20;
pub const MAX_IMAGE_BYTES: usize = 512 * 1024;
pub const MAX_TOTAL_IMAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Exam {
    pub id: String,
    pub title: String,
    pub subject: String,
    /// Khối/lớp dạng chuỗi tự do, ví dụ `"7"` hoặc `"7A9"`.
    pub grade: String,
    pub questions: Vec<Question>,
    pub sections: Vec<ExamSection>,
    pub groups: Vec<QuestionGroup>,
    pub images: Vec<ExamImage>,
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
    group_id: String,
    section_id: String,
    /// Câu ghép nối: cột trái/phải và cặp đúng viết dạng `1. CPU = ...`.
    match_left: Vec<String>,
    match_right: Vec<String>,
    match_pairs: Vec<(String, String)>,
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
/// Bỏ dấu tiếng Việt + hạ chữ thường để tìm kiếm/lọc ngân hàng đề
/// ("Tin hoc" khớp "Tin học").
pub fn fold_vi(s: &str) -> String {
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
        "MULTI" | "NHIEU" | "CHONNHIEU" => Kind::Multi,
        "MATCH" | "GHEP" | "GHEPNOI" => Kind::Matching,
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
                None => {
                    *error = Some(format!(
                    "Điểm ghi trong thẻ [{name}] không hợp lệ: \"{spec}\" (ví dụ đúng: |diem=0.5)."
                ))
                }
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
                let inner = after_open[..close].trim();
                out.push_str(&rest[..open]);
                if inner.starts_with("IMG:") {
                    // Mốc ảnh [[IMG:id]] không phải chỗ trống điền khuyết.
                    out.push_str(&rest[open..open + 2 + close + 2]);
                } else {
                    out.push_str("____");
                    blanks.push(inner.to_string());
                }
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
        Kind::Multi => {
            // "A, C" / "AC" / "a và c": mọi chữ cái khớp phương án, bỏ trùng.
            let mut out: Vec<String> = Vec::new();
            for ch in line.chars() {
                let upper = ch.to_ascii_uppercase();
                if options.iter().any(|(id, _)| id == &upper.to_string())
                    && !out.contains(&upper.to_string())
                {
                    out.push(upper.to_string());
                }
            }
            out
        }
        Kind::Matching => {
            // "1-b, 2-a" / "1=b 2=a": correct[i] = mã phải cho trái i+1.
            let mut out = vec![String::new(); options.len()];
            for token in line.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
                let token = token.trim();
                if token.is_empty() {
                    continue;
                }
                if let Some((left, right)) = token.split_once(['-', '=', ':', '>']) {
                    if let Ok(n) = left.trim().parse::<usize>() {
                        if n >= 1 && n <= out.len() {
                            out[n - 1] = right.trim().to_ascii_lowercase();
                        }
                    }
                }
            }
            if out.iter().all(|v| v.is_empty()) {
                Vec::new()
            } else {
                out
            }
        }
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
    let marked_count = builder.options.iter().filter(|(_, _, m)| *m).count();
    let kind = builder
        .kind
        .unwrap_or(if has_options && first_uppercase && marked_count > 1 {
            // Không gắn thẻ mà đánh dấu * nhiều phương án: câu nhiều đáp án.
            Kind::Multi
        } else if has_options && first_uppercase {
            Kind::Mcq
        } else if has_options {
            Kind::TrueFalse
        } else if !blanks.is_empty() {
            Kind::Fill
        } else {
            Kind::Essay
        });

    // Chuẩn hóa mã phương án theo loại câu: trắc nghiệm A/B/C…, Đúng/Sai a/b/c…
    let mut options: Vec<(String, String)> = builder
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
    let mut right_options: Vec<(String, String)> = Vec::new();
    if kind == Kind::Matching {
        // Hai cách viết: cặp `1. CPU = Bộ xử lý` (đáp án theo thứ tự cặp)
        // hoặc hai cột riêng + dòng `Đáp án: 1-b, 2-a`.
        let (left, right): (Vec<String>, Vec<String>) = if !builder.match_pairs.is_empty() {
            builder.match_pairs.iter().cloned().unzip()
        } else {
            (builder.match_left.clone(), builder.match_right.clone())
        };
        options = left
            .iter()
            .enumerate()
            .map(|(i, text)| ((i + 1).to_string(), text.trim().to_string()))
            .collect();
        right_options = right
            .iter()
            .enumerate()
            .map(|(i, text)| {
                (
                    ((b'a' + i as u8) as char).to_string(),
                    text.trim().to_string(),
                )
            })
            .collect();
    }

    let correct = match kind {
        Kind::Matching => {
            if !builder.match_pairs.is_empty() {
                right_options.iter().map(|(id, _)| id.clone()).collect()
            } else if let Some(line) = &builder.answer_line {
                correct_from_answer_line(kind, &options, line)
            } else {
                Vec::new()
            }
        }
        Kind::Mcq | Kind::Multi => {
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
        right_options,
        group_id: builder.group_id.clone(),
        section_id: builder.section_id.clone(),
    }
}

/// Chia điểm mặc định: câu chưa ghi điểm chia đều phần còn lại của tổng
/// 10 điểm (sau khi trừ điểm các câu đã ghi), làm tròn từng câu, câu chưa
/// ghi điểm cuối cùng bù phần dư để tổng đúng 10 000 milli. Nếu mọi câu đã
/// ghi điểm thì giữ nguyên. Nếu điểm đã ghi vượt tổng, câu chưa ghi nhận 0
/// và validate sẽ báo lỗi điểm.
fn assign_default_points(questions: &mut [Question], explicit: &[bool]) {
    assign_points_to_total(questions, explicit, DEFAULT_TOTAL_MILLI);
}
fn assign_points_to_total(questions: &mut [Question], explicit: &[bool], total: i64) {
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
    let remaining = total - explicit_total;
    let n = unspecified.len() as i64;
    if remaining <= 0 {
        for i in unspecified {
            questions[i].points_milli = 0;
        }
        return;
    }
    let base = ((remaining * 2 + n) / (2 * n)).max(1);
    let last = *unspecified.last().unwrap();
    for i in &unspecified {
        questions[*i].points_milli = base;
    }
    questions[last].points_milli = remaining - base * (n - 1);
}
/// Chia điểm theo phần: câu ghi điểm riêng giữ nguyên, câu chưa ghi chia
/// đều phần điểm còn lại của đúng phần đó. Lệch tổng được validate báo rõ.
fn assign_section_points(questions: &mut [Question], explicit: &[bool], sections: &[ExamSection]) {
    if sections.is_empty() {
        assign_default_points(questions, explicit);
        return;
    }
    for section in sections {
        let idx: Vec<usize> = questions
            .iter()
            .enumerate()
            .filter(|(_, q)| q.section_id == section.id)
            .map(|(i, _)| i)
            .collect();
        if idx.is_empty() {
            continue;
        }
        let mut qs: Vec<Question> = idx.iter().map(|i| questions[*i].clone()).collect();
        let ex: Vec<bool> = idx.iter().map(|i| explicit[*i]).collect();
        assign_points_to_total(&mut qs, &ex, section.points_milli);
        for (pos, i) in idx.into_iter().enumerate() {
            questions[i].points_milli = qs[pos].points_milli;
        }
    }
    // Câu nằm ngoài mọi phần (trước tiêu đề phần đầu tiên): chia phần còn
    // lại của thang 10 sau khi trừ tổng các phần, validate sẽ báo lệch nếu có.
    let outside: Vec<usize> = questions
        .iter()
        .enumerate()
        .filter(|(_, q)| q.section_id.is_empty())
        .map(|(i, _)| i)
        .collect();
    if !outside.is_empty() {
        let section_total: i64 = sections.iter().map(|x| x.points_milli).sum();
        let mut qs: Vec<Question> = outside.iter().map(|i| questions[*i].clone()).collect();
        let ex: Vec<bool> = outside.iter().map(|i| explicit[*i]).collect();
        assign_points_to_total(&mut qs, &ex, (DEFAULT_TOTAL_MILLI - section_total).max(0));
        for (pos, i) in outside.into_iter().enumerate() {
            questions[i].points_milli = qs[pos].points_milli;
        }
    }
}
fn parse_section_line(line: &str) -> Option<Result<(String, i64), String>> {
    let folded = fold_vi(line).to_ascii_uppercase();
    let is_tag = folded.starts_with("[PHAN") || folded.starts_with("[SECTION");
    // Chỉ tiêu đề tự nhiên "Phần I." / "Phần 2:" / "Phần A." mới là
    // phần thi; "Phần mềm/cứng/trăm/tử..." là nội dung câu hỏi Tin học.
    let is_natural = folded
        .strip_prefix("PHAN ")
        .map(|rest| {
            let mut chars = rest.chars();
            let token: String = chars
                .by_ref()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            let next = chars.next();
            !token.is_empty()
                && (token.chars().all(|c| c.is_ascii_digit())
                    || token.chars().all(|c| "IVXLCDM".contains(c))
                    || token.len() == 1)
                && matches!(next, Some('.') | Some(':') | Some('-') | Some(')'))
        })
        .unwrap_or(false);
    if !is_tag && !is_natural {
        return None;
    }
    // Điểm: |diem=6, (6 điểm), 6 điểm ở cuối.
    let mut points = None;
    for token in fold_vi(line).split(|c: char| {
        c.is_whitespace() || c == '|' || c == '[' || c == ']' || c == '(' || c == ')' || c == ':'
    }) {
        if let Some(v) = token.strip_prefix("diem=") {
            points = parse_points_milli(v);
        }
    }
    if points.is_none() {
        let folded2 = fold_vi(line);
        if let Some(pos) = folded2.rfind(" diem") {
            let before = &folded2[..pos];
            let num: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            points = parse_points_milli(&num);
        }
    }
    let title = if is_tag {
        line[line.find(']').map(|i| i + 1).unwrap_or(line.len())..]
            .trim()
            .to_string()
    } else {
        line.trim().to_string()
    };
    match points {
        Some(p) if p>0 => Some(Ok((if title.is_empty(){"Phần thi".into()}else{title},p))),
        _ => Some(Err(format!("Tiêu đề phần thi thiếu điểm hợp lệ: \"{line}\". Viết ví dụ [PHAN|diem=6] Phần I. Trắc nghiệm."))),
    }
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
    parse_exam_text_with_images(id, title, subject, grade, text, Vec::new())
}

/// Như [`parse_exam_text`] nhưng kèm ảnh nhúng đã trích từ Word .docx
/// (đợt 2). Ảnh được tham chiếu trong văn bản bằng mốc `[[IMG:<id>]]`;
/// nhóm câu dùng chung đoạn văn viết:
///
/// ```text
/// [GROUP] Đọc đoạn văn sau rồi trả lời Câu 1-2.
/// <đoạn văn / [[IMG:img1]]>
/// [MCQ] Câu 1: ...
/// [MCQ] Câu 2: ...
/// [/GROUP]
/// ```
pub fn parse_exam_text_with_images(
    id: &str,
    title: &str,
    subject: &str,
    grade: &str,
    text: &str,
    images: Vec<ExamImage>,
) -> Result<Exam, Vec<String>> {
    let mut errors: Vec<String> = Vec::new();
    let mut builders: Vec<Builder> = Vec::new();
    let mut groups: Vec<QuestionGroup> = Vec::new();
    let mut sections: Vec<ExamSection> = Vec::new();
    let mut current_section_id = String::new();
    // Nhóm đang mở: (mã nhóm, các dòng đoạn văn, đã có câu nào chưa).
    let mut current_group: Option<(String, Vec<String>, bool)> = None;
    // Bảng đáp án ở cuối đề (thường là bảng Word "Câu | Đáp án"):
    // `BẢNG ĐÁP ÁN` rồi các mục `1=C 2=A 3=AC` hoặc mỗi dòng `1\tC`.
    let mut in_answer_key = false;
    let mut answer_key: Vec<(usize, String)> = Vec::new();

    // Nếu toàn văn bản không có mốc Câu/thẻ nào, coi cả đoạn là một câu
    // (ví dụ giáo viên dán một câu điền khuyết). Nếu có mốc, phần chữ trước
    // câu đầu tiên (tiêu đề, hướng dẫn chung) được bỏ qua.
    let has_marker = text.lines().any(|line| {
        let trimmed = line.trim();
        parse_tag(trimmed).is_some()
            || parse_question_marker(trimmed).is_some()
            || parse_section_line(trimmed).is_some()
    });
    if !has_marker && !text.trim().is_empty() {
        builders.push(Builder::default());
    }

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let folded_line = fold_vi(line).to_ascii_uppercase();
        if folded_line.starts_with("BANG DAP AN") || folded_line.starts_with("[DAP AN]") {
            in_answer_key = true;
            continue;
        }
        if in_answer_key {
            // Dòng bảng Word: "1\tC" / "Câu 1\tC"; dòng gọn: "1=C 2=A".
            let cells: Vec<&str> = line
                .split('\t')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect();
            let mut parsed_any = false;
            if cells.len() >= 2 {
                let num: String = cells[0].chars().filter(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = num.parse::<usize>() {
                    if n >= 1 && !cells[1].is_empty() {
                        answer_key.push((n, cells[1].to_string()));
                        parsed_any = true;
                    }
                }
            }
            if !parsed_any {
                for token in line.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
                    let token = token.trim();
                    if let Some((left, right)) = token.split_once(['=', ':', '-']) {
                        let num: String = left.chars().filter(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = num.parse::<usize>() {
                            if n >= 1 && !right.trim().is_empty() {
                                answer_key.push((n, right.trim().to_string()));
                            }
                        }
                    }
                }
            }
            continue;
        }
        if current_group.is_none() {
            if let Some(section_result) = parse_section_line(line) {
                match section_result {
                    Ok((title, points_milli)) => {
                        let id = format!("s{}", sections.len() + 1);
                        current_section_id = id.clone();
                        sections.push(ExamSection {
                            id,
                            title,
                            points_milli,
                        });
                    }
                    Err(e) => errors.push(e),
                }
                continue;
            }
        }
        // Mở/đóng nhóm câu dùng chung đoạn văn (đợt 2).
        if folded_line.starts_with("[GROUP]") || folded_line.starts_with("[NHOM]") {
            if current_group.is_some() {
                errors.push("Nhóm câu trước chưa đóng bằng [/GROUP] đã mở nhóm mới.".to_string());
            }
            let rest = line[line.find(']').map(|i| i + 1).unwrap_or(line.len())..].trim();
            let gid = format!("g{}", groups.len() + 1);
            let mut text_lines = Vec::new();
            if !rest.is_empty() {
                text_lines.push(rest.to_string());
            }
            current_group = Some((gid, text_lines, false));
            continue;
        }
        if folded_line.starts_with("[/GROUP]") || folded_line.starts_with("[/NHOM]") {
            match current_group.take() {
                Some((gid, text_lines, has_question)) => {
                    if !has_question {
                        errors.push(format!(
                            "Nhóm {gid} chưa có câu hỏi nào. Thầy đặt các câu của nhóm trước dòng [/GROUP]."
                        ));
                    }
                    groups.push(QuestionGroup {
                        id: gid,
                        text: text_lines.join("\n"),
                    });
                }
                None => {
                    errors.push("Có dòng [/GROUP] nhưng chưa mở nhóm bằng [GROUP].".to_string())
                }
            }
            continue;
        }
        // Trong nhóm mà chưa tới câu đầu tiên: dòng chữ là đoạn văn dùng
        // chung (trừ thẻ loại câu / mốc Câu mở câu đầu của nhóm).
        if let Some((_, text_lines, has_question)) = &mut current_group {
            if !*has_question && parse_tag(line).is_none() && parse_question_marker(line).is_none()
            {
                text_lines.push(line.to_string());
                continue;
            }
        }
        // Thẻ loại câu mở câu mới; phần còn lại có thể chứa "Câu n:".
        if let Some((kind, points, rest, tag_error)) = parse_tag(line) {
            if let Some(e) = tag_error {
                errors.push(e);
            }
            let mut builder = Builder {
                kind: Some(kind),
                points_milli: points,
                group_id: current_group
                    .as_ref()
                    .map(|(gid, _, _)| gid.clone())
                    .unwrap_or_default(),
                section_id: current_section_id.clone(),
                ..Builder::default()
            };
            if let Some((_, _, has_question)) = &mut current_group {
                *has_question = true;
            }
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
                group_id: current_group
                    .as_ref()
                    .map(|(gid, _, _)| gid.clone())
                    .unwrap_or_default(),
                section_id: current_section_id.clone(),
                ..Builder::default()
            });
            if let Some((_, _, has_question)) = &mut current_group {
                *has_question = true;
            }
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

    if let Some((gid, text_lines, has_question)) = current_group.take() {
        // Thiếu [/GROUP] ở cuối đề: vẫn nhận nhóm nhưng báo lỗi để thầy
        // biết phạm vi nhóm có thể chưa đúng ý.
        errors.push(format!("Nhóm {gid} chưa đóng bằng [/GROUP] ở cuối đề."));
        if !has_question {
            errors.push(format!("Nhóm {gid} chưa có câu hỏi nào."));
        }
        groups.push(QuestionGroup {
            id: gid,
            text: text_lines.join("\n"),
        });
    }
    if builders.is_empty() {
        errors.push(
            "Đề chưa có câu hỏi nào. Hãy bắt đầu mỗi câu bằng \"Câu 1:\", \"Câu 2:\"…".to_string(),
        );
        return Err(errors);
    }

    for (n, answer) in &answer_key {
        if let Some(builder) = builders.get_mut(n - 1) {
            if builder.answer_line.is_none() {
                builder.answer_line = Some(answer.clone());
            }
        } else {
            errors.push(format!(
                "Bảng đáp án có câu {n} nhưng đề chỉ có {} câu.",
                builders.len()
            ));
        }
    }
    let explicit: Vec<bool> = builders.iter().map(|b| b.points_milli.is_some()).collect();
    let mut questions: Vec<Question> = builders
        .into_iter()
        .enumerate()
        .map(|(i, b)| finalize_builder(i, b))
        .collect();
    assign_section_points(&mut questions, &explicit, &sections);

    let exam = Exam {
        id: id.trim().to_string(),
        title: title.trim().to_string(),
        subject: subject.trim().to_string(),
        grade: grade.trim().to_string(),
        questions,
        sections,
        groups,
        images,
    };
    errors.extend(validate_exam(&exam));
    if errors.is_empty() {
        Ok(exam)
    } else {
        Err(errors)
    }
}

/// Một dòng của câu ghép nối: cặp `1. CPU = Bộ xử lý trung tâm`, mục cột
/// trái `1. CPU`, mục cột phải `a. Bộ xử lý trung tâm`. Dòng khác là nội
/// dung câu hỏi.
fn process_match_line(builder: &mut Builder, line: &str) {
    let line = line.trim();
    // Cặp viết sẵn: tách ở " = " hoặc " -> " đầu tiên.
    for sep in [" = ", " -> ", " → "] {
        if let Some((left, right)) = line.split_once(sep) {
            let left = strip_list_marker(left.trim());
            let right = right.trim();
            if !left.is_empty() && !right.is_empty() {
                builder
                    .match_pairs
                    .push((left.to_string(), right.to_string()));
                return;
            }
        }
    }
    if let Some(text) = strip_numbered_item(line) {
        builder.match_left.push(text.to_string());
        return;
    }
    if let Some(text) = strip_lettered_item(line) {
        builder.match_right.push(text.to_string());
        return;
    }
    builder.push_text_line(line);
}

/// Bỏ mốc liệt kê đầu dòng (`1.` `2)` `a.` `b)` `-`) nếu có.
fn strip_list_marker(s: &str) -> &str {
    if let Some(t) = strip_numbered_item(s) {
        return t;
    }
    if let Some(t) = strip_lettered_item(s) {
        return t;
    }
    s.strip_prefix("- ").map(str::trim).unwrap_or(s)
}

fn strip_numbered_item(s: &str) -> Option<&str> {
    let digits: usize = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 2 {
        return None;
    }
    let rest = &s[digits..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if rest.starts_with(char::is_whitespace) && !rest.trim().is_empty() {
        Some(rest.trim())
    } else {
        None
    }
}

fn strip_lettered_item(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let rest = chars.as_str();
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if rest.starts_with(char::is_whitespace) && !rest.trim().is_empty() {
        Some(rest.trim())
    } else {
        None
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
    if builder.kind == Some(Kind::Matching) {
        process_match_line(builder, line);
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

/// Giải mã base64 chuẩn (có đệm `=`), trả `None` nếu sai định dạng.
/// Dùng kiểm tra ảnh nhúng; không dùng cho mục đích bảo mật.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && chunk[..4 - pad].contains(&b'=')) {
            return None;
        }
        let mut n: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' {
                if i < 4 - pad {
                    return None;
                }
                0
            } else {
                val(c)?
            };
            n = (n << 6) | v;
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Mã hóa base64 chuẩn (dùng khi trích ảnh phía máy giáo viên/kiểm thử).
pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Nhận diện loại ảnh thật từ byte đầu (chống khai mime giả): chỉ nhận
/// PNG/JPEG/GIF/WebP — định dạng trình duyệt học sinh hiển thị được.
pub fn image_mime_from_bytes(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Các mã ảnh được tham chiếu bằng mốc `[[IMG:id]]` trong một đoạn chữ.
pub fn image_refs(text: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("[[IMG:") {
        let after = &rest[open + 6..];
        match after.find("]]") {
            Some(close) => {
                refs.push(after[..close].trim().to_string());
                rest = &after[close + 2..];
            }
            None => break,
        }
    }
    refs
}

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
            Kind::Mcq | Kind::Multi => {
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
                } else if q.kind == Kind::Mcq && q.correct.len() > 1 {
                    errors.push(format!(
                        "{label}: câu trắc nghiệm chỉ có một đáp án đúng nhưng đang đánh dấu {}. Thầy đổi thẻ thành [MULTI] nếu câu có nhiều đáp án đúng.",
                        q.correct.len()
                    ));
                } else if q.kind == Kind::Multi && q.correct.len() < 2 {
                    errors.push(format!(
                        "{label}: câu nhiều đáp án cần ít nhất 2 đáp án đúng (đang đánh dấu {}).",
                        q.correct.len()
                    ));
                }
                let mut seen_correct: Vec<&str> = Vec::new();
                for c in &q.correct {
                    if seen_correct.contains(&c.as_str()) {
                        errors.push(format!("{label}: đáp án \"{c}\" bị đánh dấu trùng."));
                    }
                    seen_correct.push(c.as_str());
                    if !q.options.iter().any(|(id, _)| id == c) {
                        errors.push(format!("{label}: đáp án \"{c}\" không khớp phương án nào."));
                    }
                }
            }
            Kind::Matching => {
                if q.options.len() < 2 {
                    errors.push(format!(
                        "{label}: câu ghép nối cần ít nhất 2 mục cột trái (hiện có {}). Viết mỗi cặp một dòng, ví dụ \"1. CPU = Bộ xử lý trung tâm\".",
                        q.options.len()
                    ));
                }
                if q.right_options.len() < q.options.len() {
                    errors.push(format!(
                        "{label}: cột phải có {} mục, ít hơn cột trái {} mục.",
                        q.right_options.len(),
                        q.options.len()
                    ));
                }
                for (i, (rid, rtext)) in q.right_options.iter().enumerate() {
                    if rtext.trim().is_empty() {
                        errors.push(format!("{label}: mục cột phải {rid} thiếu nội dung."));
                    }
                    for (other_id, other_text) in &q.right_options[..i] {
                        if normalize_fill(other_text) == normalize_fill(rtext)
                            && !rtext.trim().is_empty()
                        {
                            errors.push(format!(
                                "{label}: mục cột phải {other_id} và {rid} có nội dung trùng nhau."
                            ));
                        }
                    }
                }
                if q.correct.is_empty() {
                    errors.push(format!(
                        "{label}: chưa có đáp án ghép nối (viết cặp \"1. Trái = Phải\" hoặc thêm dòng \"Đáp án: 1-b, 2-a\")."
                    ));
                } else if q.correct.len() != q.options.len() {
                    errors.push(format!(
                        "{label}: số đáp án ghép nối ({}) không bằng số mục cột trái ({}).",
                        q.correct.len(),
                        q.options.len()
                    ));
                } else {
                    let mut used: Vec<&str> = Vec::new();
                    for (i, c) in q.correct.iter().enumerate() {
                        if c.trim().is_empty() {
                            errors.push(format!(
                                "{label}: mục cột trái {} chưa có đáp án ghép.",
                                i + 1
                            ));
                        } else if !q.right_options.iter().any(|(id, _)| id == c) {
                            errors.push(format!(
                                "{label}: đáp án ghép \"{c}\" không khớp mục cột phải nào."
                            ));
                        } else if used.contains(&c.as_str()) {
                            errors.push(format!(
                                "{label}: mục cột phải \"{c}\" được ghép cho hai mục cột trái."
                            ));
                        }
                        used.push(c.as_str());
                    }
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
        if !q.group_id.is_empty() && !exam.groups.iter().any(|g| g.id == q.group_id) {
            errors.push(format!(
                "{label}: thuộc nhóm \"{}\" không tồn tại trong đề.",
                q.group_id
            ));
        }
    }
    if !exam.sections.is_empty() {
        let mut seen_sections: Vec<&str> = Vec::new();
        let mut section_total = 0i64;
        for section in &exam.sections {
            if seen_sections.contains(&section.id.as_str()) {
                errors.push(format!("Phần thi \"{}\" bị trùng mã.", section.id));
            }
            seen_sections.push(section.id.as_str());
            if section.title.trim().is_empty() {
                errors.push("Phần thi thiếu tên.".into());
            }
            if section.points_milli <= 0 {
                errors.push(format!("{}: điểm phần phải lớn hơn 0.", section.title));
            }
            section_total += section.points_milli;
            let qs: Vec<&Question> = exam
                .questions
                .iter()
                .filter(|q| q.section_id == section.id)
                .collect();
            if qs.is_empty() {
                errors.push(format!(
                    "{}: chưa có câu hỏi nào thuộc phần này.",
                    section.title
                ));
            }
            let sum: i64 = qs.iter().map(|q| q.points_milli).sum();
            if sum != section.points_milli {
                errors.push(format!("{}: tổng điểm các câu là {} milli nhưng điểm phần khai là {} milli, lệch {} milli. Thầy sửa điểm phần hoặc điểm từng câu.",section.title,sum,section.points_milli,sum-section.points_milli));
            }
        }
        for q in &exam.questions {
            if q.section_id.is_empty() {
                errors.push(format!(
                    "Câu {} nằm ngoài mọi phần thi. Thầy đặt câu sau tiêu đề [PHAN|diem=...].",
                    q.id
                ));
            } else if !exam.sections.iter().any(|x| x.id == q.section_id) {
                errors.push(format!(
                    "Câu {} thuộc phần \"{}\" không tồn tại.",
                    q.id, q.section_id
                ));
            }
        }
        if section_total != DEFAULT_TOTAL_MILLI {
            errors.push(format!("Tổng điểm các phần là {} milli, lệch thang 10000 milli (10 điểm) {} milli. Thầy sửa điểm từng phần cho khớp.",section_total,section_total-DEFAULT_TOTAL_MILLI));
        }
    }
    // Nhóm dùng chung đoạn văn.
    let mut seen_groups: Vec<&str> = Vec::new();
    for group in &exam.groups {
        if seen_groups.contains(&group.id.as_str()) {
            errors.push(format!("Nhóm \"{}\" bị trùng mã.", group.id));
        }
        seen_groups.push(group.id.as_str());
        if group.text.trim().is_empty() {
            errors.push(format!(
                "Nhóm {}: thiếu đoạn văn/hình ảnh dùng chung (viết nội dung ngay sau [GROUP]).",
                group.id
            ));
        }
        if !exam.questions.iter().any(|q| q.group_id == group.id) {
            errors.push(format!(
                "Nhóm {}: chưa có câu hỏi nào thuộc nhóm.",
                group.id
            ));
        }
    }
    // Ảnh nhúng: giới hạn số lượng/kích thước, mime thật, mốc tham chiếu.
    if exam.images.len() > MAX_EXAM_IMAGES {
        errors.push(format!(
            "Đề có {} ảnh, vượt giới hạn {MAX_EXAM_IMAGES} ảnh.",
            exam.images.len()
        ));
    }
    let mut total_image_bytes = 0usize;
    let mut seen_images: Vec<&str> = Vec::new();
    for image in &exam.images {
        if image.id.trim().is_empty()
            || !image
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            errors.push(format!("Ảnh \"{}\": mã ảnh không hợp lệ.", image.id));
        }
        if seen_images.contains(&image.id.as_str()) {
            errors.push(format!("Ảnh \"{}\" bị trùng mã.", image.id));
        }
        seen_images.push(image.id.as_str());
        match base64_decode(&image.data_b64) {
            None => errors.push(format!(
                "Ảnh {}: dữ liệu ảnh hỏng (không giải mã được). Thầy nhập lại file Word.",
                image.id
            )),
            Some(data) => {
                total_image_bytes += data.len();
                if data.len() > MAX_IMAGE_BYTES {
                    errors.push(format!(
                        "Ảnh {} nặng {} KB, vượt giới hạn {} KB/ảnh. Thầy giảm kích thước ảnh trong Word rồi nhập lại.",
                        image.id,
                        data.len() / 1024,
                        MAX_IMAGE_BYTES / 1024
                    ));
                }
                match image_mime_from_bytes(&data) {
                    None => errors.push(format!(
                        "Ảnh {}: không phải PNG/JPEG/GIF/WebP nên máy học sinh không hiển thị được.",
                        image.id
                    )),
                    Some(real_mime) if real_mime != image.mime => errors.push(format!(
                        "Ảnh {}: loại ảnh khai là {} nhưng dữ liệu thật là {real_mime}.",
                        image.id, image.mime
                    )),
                    _ => {}
                }
            }
        }
    }
    if total_image_bytes > MAX_TOTAL_IMAGE_BYTES {
        errors.push(format!(
            "Tổng ảnh trong đề nặng {} KB, vượt giới hạn {} KB. Thầy giảm số lượng/kích thước ảnh.",
            total_image_bytes / 1024,
            MAX_TOTAL_IMAGE_BYTES / 1024
        ));
    }
    let mut referenced: Vec<String> = Vec::new();
    for group in &exam.groups {
        referenced.extend(image_refs(&group.text));
    }
    for q in &exam.questions {
        referenced.extend(image_refs(&q.text));
        for (_, text) in q.options.iter().chain(q.right_options.iter()) {
            referenced.extend(image_refs(text));
        }
    }
    for r in &referenced {
        if !exam.images.iter().any(|img| &img.id == r) {
            errors.push(format!(
                "Mốc ảnh [[IMG:{r}]] không có ảnh tương ứng (ảnh có thể đã bị bỏ khi nhập Word vì quá nặng hoặc sai định dạng)."
            ));
        }
    }
    for image in &exam.images {
        if !referenced.iter().any(|r| r == &image.id) {
            errors.push(format!(
                "Ảnh {} không được dùng ở câu/nhóm nào (thiếu mốc [[IMG:{}]]). Thầy xóa mốc thừa hoặc nhập lại.",
                image.id, image.id
            ));
        }
    }
    errors
}

/// File khóa do ứng dụng văn phòng tạo cạnh file đang mở:
/// Word/Excel/PowerPoint dùng `~$...`, LibreOffice dùng
/// `.~lock.<tên file>#`. Không bao giờ là file bài làm/file bắt buộc.
pub fn is_office_lock_file_name(name_or_relative_path: &str) -> bool {
    let base = name_or_relative_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name_or_relative_path)
        .trim();
    if base.len() > 2 && base.starts_with("~$") {
        return true;
    }
    let lower = base.to_ascii_lowercase();
    lower.len() > ".~lock.".len() && lower.starts_with(".~lock.")
}

/// Địa chỉ ô bảng tính đúng dạng Excel/LibreOffice đọc được, ví dụ
/// `D2`, `AA10`. Chặn `2D`, `D`, `D0`, `D02`, `$D$2`, `D2:E5` ngay
/// lúc phát đề thay vì để kiểm tra tự động luôn sai lặng lẽ.
fn is_valid_cell_ref(raw: &str) -> bool {
    let cell = raw.trim().to_ascii_uppercase();
    let split = cell
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(cell.len());
    let (letters, digits) = cell.split_at(split);
    if letters.is_empty()
        || letters.len() > 3
        || !letters.chars().all(|c| c.is_ascii_alphabetic())
        || digits.is_empty()
        || !digits.chars().all(|c| c.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return false;
    }
    let mut column: u32 = 0;
    for c in letters.chars() {
        column = column * 26 + (c as u32 - 'A' as u32 + 1);
    }
    let row: u32 = digits.parse().unwrap_or(0);
    (1..=16_384).contains(&column) && (1..=1_048_576).contains(&row)
}

/// Tên trang tính hợp lệ: không trống, tối đa 31 ký tự, không chứa
/// ký tự Excel/LibreOffice cấm trong tên sheet.
fn is_valid_sheet_name(raw: &str) -> bool {
    let sheet = raw.trim();
    !sheet.is_empty()
        && sheet.chars().count() <= 31
        && !sheet.starts_with('\'')
        && !sheet.ends_with('\'')
        && !sheet
            .chars()
            .any(|c| c.is_control() || matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
}

/// Số lượng kỳ vọng của kiểm tra đếm (số bảng/ảnh/danh sách/trang/
/// dung lượng tối thiểu): phải là số nguyên dương viết bằng chữ số,
/// chặn rỗng, chữ, số âm, số thập phân và 0 ngay lúc phát đề thay vì
/// để bộ chấm tự hiểu thành 1.
fn parse_positive_count(raw: &str) -> Option<u64> {
    let text = raw.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok().filter(|n| *n > 0)
}

/// Kiểm tra chặt cấu hình kiểm tra thực hành ngay lúc phát đề: gồm
/// toàn bộ `validate_practical_config` cộng các lỗi cấu hình mà bộ
/// chấm tự động trước đây bỏ qua lặng lẽ — nội dung kỳ vọng rỗng, số
/// lượng không phải số nguyên dương, ô/sheet sai định dạng, tên file
/// bắt buộc/file dữ liệu rỗng, trùng hoặc là file khóa Office, điểm
/// âm/vượt thang/tổng lệch. `starter_relative_paths` là danh sách
/// file dữ liệu ban đầu phía API nhận được (trước khi dựng metadata).
/// Trả danh sách lỗi tiếng Việt; rỗng = phát đề được.
pub fn validate_practical_config_strict(
    config: &crate::practical::PracticalConfig,
    starter_relative_paths: &[String],
) -> Vec<String> {
    use crate::practical::{
        is_known_check_kind, normalize_relative_path, validate_practical_config,
        MAX_PRACTICAL_FILE_BYTES,
    };
    let mut errors = Vec::new();
    if !config.enabled {
        return errors;
    }
    // Chặn độ lớn bất thường trước khi cộng tổng điểm, tránh tràn số
    // với cấu hình gửi thẳng qua API (điểm milli tối đa 100 điểm).
    let mut magnitudes_sane = true;
    if config.criteria.len() > 200 || config.checks.len() > 1000 || config.allowed_apps.len() > 20 {
        errors.push("Cấu hình thực hành có quá nhiều tiêu chí/kiểm tra/ứng dụng.".into());
        magnitudes_sane = false;
    }
    for criterion in &config.criteria {
        if criterion.max_milli.abs() > 100_000 {
            errors.push(format!(
                "Tiêu chí '{}' có điểm tối đa vượt thang 100 điểm.",
                criterion.label
            ));
            magnitudes_sane = false;
        }
    }
    for check in &config.checks {
        if check.points_milli.abs() > 100_000 {
            errors.push(format!(
                "Kiểm tra '{}' có điểm vượt thang 100 điểm.",
                check.label
            ));
            magnitudes_sane = false;
        }
    }
    if magnitudes_sane {
        errors.extend(validate_practical_config(config));
    }

    // File bắt buộc: tên rỗng/trùng/file khóa/dung lượng tối thiểu sai
    // phải chặn ngay, không để học sinh nộp đúng tên vẫn bị thiếu file.
    for file in &config.required_files {
        if file.relative_path.trim().is_empty() {
            errors.push("Có file bài làm bắt buộc chưa nhập tên file.".into());
            continue;
        }
        if is_office_lock_file_name(&file.relative_path) {
            errors.push(format!(
                "File bắt buộc '{}' là file khóa của ứng dụng đang mở, không phải bài làm. Thầy nhập tên file chính (ví dụ BaiLam.docx).",
                file.relative_path.trim()
            ));
        }
        if file.min_bytes == 0 || file.min_bytes > MAX_PRACTICAL_FILE_BYTES {
            errors.push(format!(
                "File bắt buộc '{}' có dung lượng tối thiểu không hợp lệ (phải từ 1 byte đến {} MB).",
                file.relative_path.trim(),
                MAX_PRACTICAL_FILE_BYTES / 1024 / 1024
            ));
        }
    }
    // File dữ liệu ban đầu phía API: rỗng/trùng/file khóa.
    let mut starters: Vec<String> = Vec::new();
    for path in starter_relative_paths {
        if path.trim().is_empty() {
            errors.push("Có file dữ liệu ban đầu chưa có tên file.".into());
            continue;
        }
        if is_office_lock_file_name(path) {
            errors.push(format!(
                "File dữ liệu ban đầu '{}' là file khóa của ứng dụng đang mở nên không gửi được.",
                path.trim()
            ));
        }
        match normalize_relative_path(path) {
            Ok(normalized) => {
                let key = normalized.to_ascii_lowercase();
                if starters.contains(&key) {
                    errors.push(format!("File dữ liệu ban đầu bị trùng: {normalized}"));
                } else {
                    starters.push(key);
                }
            }
            Err(e) => errors.push(e),
        }
    }

    // Từng kiểm tra tự động: nội dung kỳ vọng, số lượng, ô và sheet
    // phải đúng định dạng theo loại kiểm tra.
    for check in &config.checks {
        let label = if check.label.trim().is_empty() {
            check.id.trim()
        } else {
            check.label.trim()
        };
        if check.relative_path.trim().is_empty() {
            errors.push(format!(
                "Kiểm tra tự động '{label}' chưa nhập tên file cần kiểm tra."
            ));
        } else if is_office_lock_file_name(&check.relative_path) {
            errors.push(format!(
                "Kiểm tra tự động '{label}' đang kiểm tra file khóa '{}' thay vì file bài làm chính.",
                check.relative_path.trim()
            ));
        }
        if !is_known_check_kind(&check.kind) {
            continue; // validate_practical_config đã báo loại không hỗ trợ.
        }
        let expected = check.expected.trim();
        match check.kind.as_str() {
            // Hai loại này không dùng nội dung kỳ vọng: file_exists
            // chỉ cần file có nội dung, sheet_exists dùng tên sheet.
            "file_exists" => {}
            "sheet_exists" => {
                if !is_valid_sheet_name(&check.sheet) {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' có tên trang tính không hợp lệ: '{}'. Thầy nhập đúng tên sheet (ví dụ Diem).",
                        check.sheet.trim()
                    ));
                }
            }
            "file_min_bytes" | "doc_table_count" | "doc_image_count" | "doc_list_count"
            | "ppt_slide_count" => match parse_positive_count(expected) {
                None => errors.push(format!(
                    "Kiểm tra tự động '{label}' cần số lượng kỳ vọng là số nguyên dương (ví dụ 1, 2), hiện là '{}'.",
                    check.expected.trim()
                )),
                Some(n) if check.kind == "file_min_bytes" && n > MAX_PRACTICAL_FILE_BYTES => {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' yêu cầu file tối thiểu {n} bytes, vượt giới hạn {} MB của một file thực hành.",
                        MAX_PRACTICAL_FILE_BYTES / 1024 / 1024
                    ));
                }
                Some(n) if check.kind != "file_min_bytes" && n > 100_000 => {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' có số lượng kỳ vọng quá lớn: {n}."
                    ));
                }
                Some(_) => {}
            },
            "cell_value" | "cell_formula_contains" | "cell_format_contains" => {
                if !is_valid_sheet_name(&check.sheet) {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' có tên trang tính không hợp lệ: '{}'. Thầy nhập đúng tên sheet (ví dụ Diem).",
                        check.sheet.trim()
                    ));
                }
                if !is_valid_cell_ref(&check.cell) {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' có địa chỉ ô không hợp lệ: '{}'. Thầy nhập dạng D2 hoặc AA10 (không có dấu $, không phải vùng ô).",
                        check.cell.trim()
                    ));
                }
                let expected_content = expected.trim_start_matches('=').trim();
                if expected_content.is_empty() {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' chưa nhập nội dung kỳ vọng của ô."
                    ));
                }
            }
            // Các loại còn lại đều so khớp nội dung kỳ vọng trong file.
            _ => {
                if expected.is_empty() {
                    errors.push(format!(
                        "Kiểm tra tự động '{label}' chưa nhập nội dung kỳ vọng."
                    ));
                }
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
    // Phiên bản 2 (đợt 2): thêm dòng group/image và phần đuôi dòng q
    // (group_id + cột phải ghép nối). deserialize vẫn đọc bản 1 của đợt 1.
    let version = if exam.sections.is_empty() { 2 } else { 3 };
    let mut out = format!("QLPM-EXAM\t{version}\n");
    out.push_str(&format!(
        "exam\t{}\t{}\t{}\t{}\n",
        escape_field(&exam.id),
        escape_field(&exam.title),
        escape_field(&exam.subject),
        escape_field(&exam.grade),
    ));
    for section in &exam.sections {
        out.push_str(&format!(
            "section\t{}\t{}\t{}\n",
            escape_field(&section.id),
            escape_field(&section.title),
            section.points_milli
        ));
    }
    for group in &exam.groups {
        out.push_str(&format!(
            "group\t{}\t{}\n",
            escape_field(&group.id),
            escape_field(&group.text)
        ));
    }
    for image in &exam.images {
        out.push_str(&format!(
            "image\t{}\t{}\t{}\n",
            escape_field(&image.id),
            escape_field(&image.mime),
            escape_field(&image.data_b64)
        ));
    }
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
        fields.push(escape_field(&q.group_id));
        fields.push(q.right_options.len().to_string());
        for (opt_id, opt_text) in &q.right_options {
            fields.push(escape_field(opt_id));
            fields.push(escape_field(opt_text));
        }
        if version == 3 {
            fields.push(escape_field(&q.section_id));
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
    let version = match lines.next() {
        Some("QLPM-EXAM\t1") => 1,
        Some("QLPM-EXAM\t2") => 2,
        Some("QLPM-EXAM\t3") => 3,
        _ => {
            return Err(
                "Dữ liệu đề không đúng định dạng QLPM-EXAM phiên bản 1, 2 hoặc 3".to_string(),
            )
        }
    };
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
        sections: Vec::new(),
        groups: Vec::new(),
        images: Vec::new(),
    };
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if version == 3 && f.first() == Some(&"section") {
            if f.len() != 4 {
                return Err("Dòng phần thi không hợp lệ".to_string());
            }
            exam.sections.push(ExamSection {
                id: unescape_field(f[1])?,
                title: unescape_field(f[2])?,
                points_milli: f[3]
                    .parse()
                    .map_err(|_| "Điểm phần thi không hợp lệ".to_string())?,
            });
            continue;
        }
        if version >= 2 && f.first() == Some(&"group") {
            if f.len() != 3 {
                return Err("Dòng nhóm câu không hợp lệ".to_string());
            }
            exam.groups.push(QuestionGroup {
                id: unescape_field(f[1])?,
                text: unescape_field(f[2])?,
            });
            continue;
        }
        if version >= 2 && f.first() == Some(&"image") {
            if f.len() != 4 {
                return Err("Dòng ảnh không hợp lệ".to_string());
            }
            exam.images.push(ExamImage {
                id: unescape_field(f[1])?,
                mime: unescape_field(f[2])?,
                data_b64: unescape_field(f[3])?,
            });
            continue;
        }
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
        let tail_at = correct_at + 1 + correct_count;
        if version == 1 && f.len() != tail_at {
            return Err(
                "Dòng câu hỏi thừa/thiếu trường so với số phương án/đáp án đã khai".to_string(),
            );
        }
        if version >= 2 && f.len() < tail_at + 2 {
            return Err("Dòng câu hỏi thiếu phần nhóm/cột phải (phiên bản 2)".to_string());
        }
        let mut options = Vec::with_capacity(option_count);
        for i in 0..option_count {
            options.push((unescape_field(f[6 + i * 2])?, unescape_field(f[7 + i * 2])?));
        }
        let mut correct = Vec::with_capacity(correct_count);
        for i in 0..correct_count {
            correct.push(unescape_field(f[correct_at + 1 + i])?);
        }
        let (group_id, right_options, section_id) = if version >= 2 {
            let right_count: usize = f[tail_at + 1]
                .parse()
                .map_err(|_| "Số mục cột phải không hợp lệ".to_string())?;
            let expected = tail_at + 2 + right_count * 2 + if version == 3 { 1 } else { 0 };
            if f.len() != expected {
                return Err(
                    "Dòng câu hỏi thừa/thiếu trường so với số mục cột phải đã khai".to_string(),
                );
            }
            let mut right = Vec::with_capacity(right_count);
            for i in 0..right_count {
                right.push((
                    unescape_field(f[tail_at + 2 + i * 2])?,
                    unescape_field(f[tail_at + 3 + i * 2])?,
                ));
            }
            let section_id = if version == 3 {
                unescape_field(f[expected - 1])?
            } else {
                String::new()
            };
            (unescape_field(f[tail_at])?, right, section_id)
        } else {
            (String::new(), Vec::new(), String::new())
        };
        exam.questions.push(Question {
            id: unescape_field(f[1])?,
            kind,
            text: unescape_field(f[4])?,
            options,
            correct,
            points_milli,
            right_options,
            group_id,
            section_id,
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
/// Đúng/Sai dùng values dạng `<token ý>:D`/`<token ý>:S` và câu điền nhiều
/// chỗ trống dùng `1=<giá trị>`; token được dịch về mã gốc bằng
/// [`translate_student_answers`] trước khi chấm.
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
///    "options":[{"id":"o0123456789abcdef","text":"…"}],
///    "answer":{"values":["o0123456789abcdef"],"text":""}}]}
/// ```
/// Token mờ thay mã gốc trong payload học sinh. Nếu gửi mã gốc `A/B/C/D`
/// (hay `a/b/c` của cột phải ghép nối) kèm thứ tự đã đảo, học sinh xem
/// payload thô sẽ biết phương án đang hiện ở vị trí nào vốn là mã gì —
/// đối chiếu được với đáp án dạng chữ cái và suy ra thứ tự gốc. Token phụ
/// thuộc seed riêng từng học sinh (không có trong payload) và mã câu, nên
/// cùng một mã gốc ở câu khác/học sinh khác cho token khác nhau; máy giáo
/// viên dịch ngược khi nhận bài bằng [`translate_student_answers`].
fn opaque_token(seed: u64, domain: &[u8], qid: &str, orig_id: &str, prefix: char) -> String {
    // FNV-1a 64 — chỉ để làm mờ mã, không phải bảo mật. Seed 64-bit ngẫu
    // nhiên riêng từng học sinh và không gửi xuống máy học sinh.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(&seed.to_le_bytes());
    if !domain.is_empty() {
        mix(domain);
        mix(&[0]);
    }
    mix(qid.as_bytes());
    mix(&[0]);
    mix(orig_id.as_bytes());
    format!("{prefix}{hash:016x}")
}

/// Token mờ thay mã phương án/ý/cột trái (`A`, `a`, `1`, …) trong payload.
pub fn option_token(seed: u64, qid: &str, option_id: &str) -> String {
    opaque_token(seed, b"option", qid, option_id, 'o')
}

/// Token mờ thay mã cột phải của câu ghép nối trong payload. Giữ nguyên
/// cách băm cũ (không miền tách) để token cột phải không đổi so với bản
/// trước; miền của [`option_token`] khác nên không trùng token cột trái.
pub fn matching_token(seed: u64, qid: &str, right_id: &str) -> String {
    opaque_token(seed, b"", qid, right_id, 'r')
}

/// Tìm mã gốc ứng với token đã phát; `None` nếu không phải token của câu.
fn resolve_token(
    options: &[(String, String)],
    token: &str,
    token_of: impl Fn(&str) -> String,
) -> Option<String> {
    options
        .iter()
        .find(|(id, _)| token_of(id) == token.trim())
        .map(|(id, _)| id.clone())
}

/// Vô hiệu hóa giá trị không phải token đã phát: tiền tố `?` bảo đảm không
/// bao giờ khớp mã gốc khi chấm, kể cả khi học sinh gửi thẳng mã gốc
/// (`"C"`, `"a:D"`, `"1=a"`) hay token của seed/câu khác.
fn invalid_value(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        String::new()
    } else {
        format!("?{raw}")
    }
}

/// Dịch bài làm từ token payload về mã gốc để lưu/chấm: trắc nghiệm một/
/// nhiều đáp án, Đúng/Sai từng ý (`<token>:D|S`) và ghép nối
/// (`<token trái>=<token phải>`). Loại câu khác giữ nguyên. Giá trị không
/// phải token đã phát cho đúng câu/seed bị vô hiệu hóa (chấm sai), không
/// cho qua mã gốc.
pub fn translate_student_answers(exam: &Exam, seed: u64, answers: &[Answer]) -> Vec<Answer> {
    answers
        .iter()
        .map(|a| {
            let Some(q) = exam.questions.iter().find(|q| q.id == a.qid) else {
                return a.clone();
            };
            let option_of =
                |token: &str| resolve_token(&q.options, token, |id| option_token(seed, &q.id, id));
            let values: Vec<String> = match q.kind {
                Kind::Mcq | Kind::Multi => a
                    .values
                    .iter()
                    .map(|v| option_of(v).unwrap_or_else(|| invalid_value(v)))
                    .collect(),
                Kind::TrueFalse => a
                    .values
                    .iter()
                    .map(|v| match v.split_once([':', '=']) {
                        Some((token, verdict)) => match option_of(token) {
                            Some(orig) => format!("{orig}:{}", verdict.trim()),
                            None => invalid_value(v),
                        },
                        // Dạng song song "1"/"0" theo thứ tự gốc chỉ dùng
                        // nội bộ phía giáo viên; học sinh phải gửi token.
                        None => invalid_value(v),
                    })
                    .collect(),
                Kind::Matching => a
                    .values
                    .iter()
                    .map(|v| match v.split_once('=') {
                        Some((left, right)) => {
                            let left_orig = option_of(left);
                            let right_orig = resolve_token(&q.right_options, right, |id| {
                                matching_token(seed, &q.id, id)
                            });
                            match (left_orig, right_orig) {
                                (Some(l), Some(r)) => format!("{l}={r}"),
                                _ => invalid_value(v),
                            }
                        }
                        None => invalid_value(v),
                    })
                    .collect(),
                Kind::Fill | Kind::Essay => a.values.clone(),
            };
            Answer {
                qid: a.qid.clone(),
                values,
                text: a.text.clone(),
            }
        })
        .collect()
}

/// Tên cũ của [`translate_student_answers`] (trước chỉ dịch ghép nối).
/// Giữ để code gọi cũ không vỡ; code mới dùng tên mới.
pub fn translate_matching_answers(exam: &Exam, seed: u64, answers: &[Answer]) -> Vec<Answer> {
    translate_student_answers(exam, seed, answers)
}

/// Thứ tự câu hiển thị cho một seed: câu thuộc cùng nhóm đi liền nhau
/// theo thứ tự gốc trong nhóm, các khối (nhóm/câu lẻ) đảo với nhau.
pub fn question_display_order(exam: &Exam, seed: u64) -> Vec<usize> {
    let mut rng = XorShift64::new(seed);
    let mut units: Vec<Vec<usize>> = Vec::new();
    let mut seen_groups: Vec<&str> = Vec::new();
    for (i, q) in exam.questions.iter().enumerate() {
        if q.group_id.is_empty() {
            units.push(vec![i]);
        } else if !seen_groups.contains(&q.group_id.as_str()) {
            seen_groups.push(q.group_id.as_str());
            units.push(
                exam.questions
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.group_id == q.group_id)
                    .map(|(j, _)| j)
                    .collect(),
            );
        }
    }
    let section_rank = |unit: &Vec<usize>| {
        exam.sections
            .iter()
            .position(|x| x.id == exam.questions[unit[0]].section_id)
            .unwrap_or(usize::MAX / 2)
    };
    let is_essay = |unit: &Vec<usize>| unit.iter().all(|i| exam.questions[*i].kind == Kind::Essay);
    let mut buckets: Vec<(usize, bool, Vec<Vec<usize>>)> = Vec::new();
    for unit in units {
        let key = (section_rank(&unit), is_essay(&unit));
        if let Some(b) = buckets.iter_mut().find(|b| b.0 == key.0 && b.1 == key.1) {
            b.2.push(unit);
        } else {
            buckets.push((key.0, key.1, vec![unit]));
        }
    }
    buckets.sort_by_key(|b| (b.1, b.0));
    let mut out = Vec::new();
    for (_, essay, bucket) in buckets {
        if essay {
            for unit in bucket {
                out.extend(unit);
            }
        } else {
            for u in shuffled_indices(bucket.len(), &mut rng) {
                out.extend(bucket[u].iter().copied());
            }
        }
    }
    out
}

/// Token của mã phương án gốc trong bài làm đã lưu; giá trị lạ (đã bị vô
/// hiệu hóa khi nhận bài) giữ nguyên để giao diện tự bỏ qua.
fn stored_option_token(seed: u64, q: &Question, stored: &str) -> String {
    q.options
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(stored.trim()))
        .map(|(id, _)| option_token(seed, &q.id, id))
        .unwrap_or_else(|| stored.to_string())
}

/// Như [`stored_option_token`] nhưng cho mã cột phải ghép nối.
fn stored_matching_token(seed: u64, q: &Question, stored: &str) -> String {
    q.right_options
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(stored.trim()))
        .map(|(id, _)| matching_token(seed, &q.id, id))
        .unwrap_or_else(|| stored.to_string())
}

pub fn student_payload_json(exam: &Exam, seed: u64, prior: &[Answer]) -> String {
    let mut rng = XorShift64::new(seed);
    // Đảo theo khối nhóm/câu lẻ; rng tiếp tục từ cùng seed cho phương án
    // (question_display_order dùng rng riêng từ seed nên thứ tự câu ở đây
    // tính lại đúng như hàm đó, phần đảo phương án vẫn xác định theo seed).
    let question_order = question_display_order(exam, seed);
    let _ = shuffled_indices(exam.questions.len(), &mut rng);

    let mut out = String::new();
    out.push_str("{\"exam_id\":");
    out.push_str(&json_escape(&exam.id));
    out.push_str(",\"title\":");
    out.push_str(&json_escape(&exam.title));
    out.push_str(",\"subject\":");
    out.push_str(&json_escape(&exam.subject));
    out.push_str(",\"grade\":");
    out.push_str(&json_escape(&exam.grade));
    out.push_str(",\"sections\":[");
    for (i, section) in exam.sections.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        out.push_str(&json_escape(&section.id));
        out.push_str(",\"title\":");
        out.push_str(&json_escape(&section.title));
        out.push_str(&format!(",\"points_milli\":{}}}", section.points_milli));
    }
    out.push_str("],\"groups\":[");
    for (i, group) in exam.groups.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        out.push_str(&json_escape(&group.id));
        out.push_str(",\"text\":");
        out.push_str(&json_escape(&blank_out(&group.text)));
        out.push('}');
    }
    out.push_str("],\"images\":[");
    for (i, image) in exam.images.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        out.push_str(&json_escape(&image.id));
        out.push_str(",\"mime\":");
        out.push_str(&json_escape(&image.mime));
        out.push_str(",\"data_b64\":");
        out.push_str(&json_escape(&image.data_b64));
        out.push('}');
    }
    out.push_str("],\"questions\":[");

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
        let option_order = if matches!(q.kind, Kind::Mcq | Kind::Multi | Kind::TrueFalse) {
            shuffled_indices(display_options.len(), &mut rng)
        } else {
            (0..display_options.len()).collect()
        };
        // Bài làm trước đó: bản ghi cuối cùng cho câu này thắng. Mã gốc
        // trong bài đã lưu phải đổi lại thành token mờ trước khi gửi xuống,
        // không để lộ mã gốc qua phần khôi phục.
        let prior_answer = prior.iter().rev().find(|a| a.qid == q.id);
        let (prior_values, prior_text): (Vec<String>, String) = match prior_answer {
            Some(a) => {
                let values = match q.kind {
                    Kind::Matching => a
                        .values
                        .iter()
                        .map(|v| match v.split_once('=') {
                            Some((left, right)) => format!(
                                "{}={}",
                                stored_option_token(seed, q, left),
                                stored_matching_token(seed, q, right)
                            ),
                            None => v.clone(),
                        })
                        .collect(),
                    Kind::Mcq | Kind::Multi => a
                        .values
                        .iter()
                        .map(|v| stored_option_token(seed, q, v))
                        .collect(),
                    Kind::TrueFalse => {
                        // Chuẩn hóa về dãy song song thứ tự gốc rồi sắp lại
                        // theo thứ tự hiển thị; ý chưa trả lời để rỗng.
                        let given = true_false_given(q, Some(a));
                        option_order
                            .iter()
                            .map(|&oi| match given.get(oi) {
                                Some(Some(true)) => "1".to_string(),
                                Some(Some(false)) => "0".to_string(),
                                _ => String::new(),
                            })
                            .collect()
                    }
                    Kind::Fill | Kind::Essay => a.values.clone(),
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
            // Mã phương án/ý/cột trái gửi xuống là token mờ; chỉ chỗ trống
            // điền khuyết (không phải phương án) giữ số thứ tự chỗ trống.
            let wire_id = match q.kind {
                Kind::Mcq | Kind::Multi | Kind::TrueFalse | Kind::Matching => {
                    option_token(seed, &q.id, opt_id)
                }
                Kind::Fill | Kind::Essay => opt_id.clone(),
            };
            out.push_str("{\"id\":");
            out.push_str(&json_escape(&wire_id));
            out.push_str(",\"text\":");
            out.push_str(&json_escape(&blank_out(opt_text)));
            out.push('}');
        }
        out.push_str("],\"group_id\":");
        out.push_str(&json_escape(&q.group_id));
        out.push_str(",\"section_id\":");
        out.push_str(&json_escape(&q.section_id));
        out.push_str(",\"right_options\":[");
        if q.kind == Kind::Matching {
            // Cột phải đảo thứ tự hiển thị, mã thay bằng token mờ.
            let right_order = shuffled_indices(q.right_options.len(), &mut rng);
            for (rpos, &ri) in right_order.iter().enumerate() {
                if rpos > 0 {
                    out.push(',');
                }
                let (rid, rtext) = &q.right_options[ri];
                out.push_str("{\"id\":");
                out.push_str(&json_escape(&matching_token(seed, &q.id, rid)));
                out.push_str(",\"text\":");
                out.push_str(&json_escape(&blank_out(rtext)));
                out.push('}');
            }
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
    // tiếp: Đúng/Sai gắn token ý ("<token>:D"), điền nhiều chỗ trống gắn số
    // chỗ ("1=<giá trị mã hóa phần trăm>"), điền một chỗ nằm trong text.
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
            Kind::Matching => (
                a.values
                    .iter()
                    .map(|v| match v.split_once('=') {
                        Some((left, right)) => format!(
                            "{}={}",
                            stored_option_token(seed, q, left),
                            stored_matching_token(seed, q, right)
                        ),
                        None => v.clone(),
                    })
                    .collect(),
                String::new(),
            ),
            Kind::Mcq | Kind::Multi => (
                a.values
                    .iter()
                    .map(|v| stored_option_token(seed, q, v))
                    .collect(),
                String::new(),
            ),
            Kind::TrueFalse => {
                let given = true_false_given(q, Some(a));
                let values = q
                    .options
                    .iter()
                    .zip(&given)
                    .filter_map(|((opt_id, _), g)| {
                        g.map(|g| {
                            format!(
                                "{}:{}",
                                option_token(seed, &q.id, opt_id),
                                if g { "D" } else { "S" }
                            )
                        })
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

/// Chuẩn hóa bài làm ghép nối về dãy mã phải song song cột trái.
/// Chấp nhận `["1=a", "2=c"]` lẫn dãy mã phải thuần theo thứ tự trái.
pub fn matching_given(q: &Question, answer: Option<&Answer>) -> Vec<String> {
    let mut given = vec![String::new(); q.options.len()];
    let Some(answer) = answer else { return given };
    for (i, value) in answer.values.iter().enumerate() {
        match value.split_once('=') {
            Some((left, right)) => {
                if let Some(idx) = q.options.iter().position(|(id, _)| id == left.trim()) {
                    given[idx] = right.trim().to_ascii_lowercase();
                }
            }
            None => {
                if i < given.len() {
                    given[i] = value.trim().to_ascii_lowercase();
                }
            }
        }
    }
    given
}

fn option_text<'a>(options: &'a [(String, String)], id: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|(oid, _)| oid.eq_ignore_ascii_case(id))
        .map(|(_, text)| text.as_str())
}

/// Mô tả đáp án đúng của một câu bằng chữ (phiếu phúc khảo/thống kê).
/// Chỉ dùng phía giáo viên — không đưa vào payload học sinh.
pub fn describe_correct(q: &Question) -> String {
    match q.kind {
        Kind::Mcq | Kind::Multi => q
            .correct
            .iter()
            .map(|c| match option_text(&q.options, c) {
                Some(text) => format!("{c}. {text}"),
                None => c.clone(),
            })
            .collect::<Vec<_>>()
            .join("; "),
        Kind::TrueFalse => q
            .options
            .iter()
            .zip(&q.correct)
            .map(|((id, text), c)| {
                format!("{id}) {text} — {}", if c == "1" { "Đúng" } else { "Sai" })
            })
            .collect::<Vec<_>>()
            .join("; "),
        Kind::Fill => q
            .correct
            .iter()
            .enumerate()
            .map(|(i, c)| format!("Chỗ {}: {}", i + 1, c.replace('|', " / ")))
            .collect::<Vec<_>>()
            .join("; "),
        Kind::Matching => q
            .options
            .iter()
            .zip(&q.correct)
            .map(|((id, text), c)| {
                format!(
                    "{id}. {text} → {}",
                    option_text(&q.right_options, c).unwrap_or(c.as_str())
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
        Kind::Essay => q.correct.first().cloned().unwrap_or_default(),
    }
}

/// Mô tả bài làm của học sinh cho một câu bằng chữ (phiếu phúc khảo).
pub fn describe_answer(q: &Question, answer: Option<&Answer>) -> String {
    let Some(answer) = answer else {
        return "(chưa làm)".to_string();
    };
    let text = match q.kind {
        Kind::Mcq | Kind::Multi => answer
            .values
            .iter()
            .filter(|v| !v.trim().is_empty())
            .map(|v| {
                let id = v.trim().to_ascii_uppercase();
                match option_text(&q.options, &id) {
                    Some(t) => format!("{id}. {t}"),
                    None => id,
                }
            })
            .collect::<Vec<_>>()
            .join("; "),
        Kind::TrueFalse => {
            let given = true_false_given(q, Some(answer));
            q.options
                .iter()
                .zip(&given)
                .map(|((id, t), g)| {
                    format!(
                        "{id}) {t} — {}",
                        match g {
                            Some(true) => "Đúng",
                            Some(false) => "Sai",
                            None => "(chưa chọn)",
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        }
        Kind::Fill => fill_given(q, Some(answer))
            .iter()
            .enumerate()
            .map(|(i, v)| format!("Chỗ {}: {}", i + 1, v))
            .collect::<Vec<_>>()
            .join("; "),
        Kind::Matching => {
            let given = matching_given(q, Some(answer));
            q.options
                .iter()
                .zip(&given)
                .map(|((id, t), g)| {
                    format!(
                        "{id}. {t} → {}",
                        if g.is_empty() {
                            "(chưa ghép)".to_string()
                        } else {
                            option_text(&q.right_options, g)
                                .unwrap_or(g.as_str())
                                .to_string()
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        }
        Kind::Essay => answer.text.clone(),
    };
    if text.trim().is_empty() {
        "(chưa làm)".to_string()
    } else {
        text
    }
}

/// Chấm tự động phần khách quan. Trắc nghiệm một đáp án đúng trọn câu mới
/// có điểm; nhiều đáp án chấm một phần (đúng cộng, sai trừ, sàn 0);
/// Đúng/Sai, điền khuyết và ghép nối chia đều điểm cho từng ý/chỗ
/// trống/cặp (đúng hết được trọn điểm câu); tự luận để chờ giáo viên
/// chấm (`pending_essay`).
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
            Kind::Multi => {
                // Chấm một phần hợp lí: mỗi đáp án đúng chọn được cộng
                // 1/tổng đáp án đúng, mỗi đáp án sai chọn phải trừ tương
                // đương, không xuống dưới 0. Chọn hết mọi phương án khi
                // có phương án sai sẽ bị trừ nên không lợi hơn chọn đúng.
                let chosen: Vec<String> = answer
                    .map(|a| {
                        let mut v: Vec<String> = Vec::new();
                        for value in &a.values {
                            let value = value.trim().to_ascii_uppercase();
                            if !value.is_empty() && !v.contains(&value) {
                                v.push(value);
                            }
                        }
                        v
                    })
                    .unwrap_or_default();
                let correct: Vec<String> = q
                    .correct
                    .iter()
                    .map(|c| c.trim().to_ascii_uppercase())
                    .collect();
                if correct.is_empty() {
                    (0, Some(false))
                } else {
                    let hit = chosen.iter().filter(|c| correct.contains(c)).count() as i64;
                    let miss = chosen.len() as i64 - hit;
                    let net = (hit - miss).max(0);
                    let earned = q.points_milli * net / correct.len() as i64;
                    (earned, Some(hit == correct.len() as i64 && miss == 0))
                }
            }
            Kind::Matching => {
                let n = q.options.len();
                if n == 0 {
                    (0, Some(false))
                } else {
                    let given = matching_given(q, answer);
                    let mut right = 0i64;
                    for i in 0..n {
                        if given.get(i).map(|g| g.as_str()) == q.correct.get(i).map(|c| c.as_str())
                            && q.correct.get(i).is_some_and(|c| !c.is_empty())
                        {
                            right += 1;
                        }
                    }
                    (q.points_milli * right / n as i64, Some(right == n as i64))
                }
            }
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

// ---------------------------------------------------------------------------
// Ngân hàng đề (đợt 4): gỡ đáp án để chia sẻ, xuất lại văn bản soạn đề,
// dấu vân tay nội dung để nhận diện đề trùng.
// ---------------------------------------------------------------------------

/// Bản sao đề đã gỡ mọi đáp án (đợt 4, chia sẻ không kèm đáp án):
/// - trắc nghiệm/nhiều đáp án: `correct` rỗng;
/// - Đúng/Sai, ghép nối: `correct` toàn chuỗi rỗng (validate báo thiếu);
/// - điền khuyết: nội dung giữ chỗ trống `____`, đáp án rỗng;
/// - tự luận: bỏ gợi ý chấm;
/// - mọi mốc `[[...]]` còn sót trong nội dung/phương án/nhóm (trừ
///   `[[IMG:...]]`) bị thay bằng `____` để đáp án không lộ qua nội dung.
/// Đề đã gỡ đáp án KHÔNG phát thi được (`validate_exam` báo lỗi) cho tới
/// khi giáo viên bổ sung đáp án; đó là chủ đích an toàn.
pub fn strip_exam_answers(exam: &Exam) -> Exam {
    let mut out = exam.clone();
    for group in &mut out.groups {
        group.text = blank_out(&group.text);
    }
    for q in &mut out.questions {
        q.text = blank_out(&q.text);
        for (_, text) in q.options.iter_mut().chain(q.right_options.iter_mut()) {
            *text = blank_out(text);
        }
        q.correct = match q.kind {
            Kind::Mcq | Kind::Multi | Kind::Essay => Vec::new(),
            Kind::TrueFalse | Kind::Matching => vec![String::new(); q.options.len()],
            Kind::Fill => vec![String::new(); q.correct.len().max(1)],
        };
        // Gói không đáp án không được lộ đáp án qua thứ tự gốc: phương án
        // trắc nghiệm và cột phải ghép nối bị xáo trộn xác định (không
        // bao giờ giữ nguyên thứ tự khi có từ 2 mục) rồi đánh mã lại.
        // Nếu giữ nguyên, cặp ghép 1-a/2-b và vị trí đáp án quen thuộc
        // trong đề gốc vẫn suy ra được dù đã xóa correct.
        fn shuffled_relabel(items: &mut Vec<(String, String)>, upper: bool) {
            if items.len() < 2 {
                return;
            }
            let seed = items.iter().fold(0x9e3779b97f4a7c15u64, |acc, (_, text)| {
                text.bytes()
                    .fold(acc, |a, b| (a ^ b as u64).wrapping_mul(0x100000001b3))
            });
            let mut rng = seed | 1;
            let mut order: Vec<usize> = (0..items.len()).collect();
            for i in (1..order.len()).rev() {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                order.swap(i, (rng % (i as u64 + 1)) as usize);
            }
            if order.iter().enumerate().all(|(i, &v)| i == v) {
                order.rotate_left(1);
            }
            let old = items.clone();
            *items = order
                .into_iter()
                .enumerate()
                .map(|(pos, src)| {
                    let letter = (b'a' + pos as u8) as char;
                    (
                        if upper {
                            letter.to_ascii_uppercase().to_string()
                        } else {
                            letter.to_string()
                        },
                        old[src].1.clone(),
                    )
                })
                .collect();
        }
        match q.kind {
            Kind::Mcq | Kind::Multi => shuffled_relabel(&mut q.options, true),
            Kind::Matching => shuffled_relabel(&mut q.right_options, false),
            _ => {}
        }
    }
    out
}

/// Đề còn thiếu đáp án ở câu khách quan nào không (bản nháp chia sẻ
/// không kèm đáp án). Tự luận không tính.
pub fn exam_missing_answers(exam: &Exam) -> usize {
    exam.questions
        .iter()
        .filter(|q| match q.kind {
            Kind::Essay => false,
            Kind::Mcq | Kind::Multi => q.correct.is_empty(),
            Kind::TrueFalse | Kind::Matching => {
                q.correct.is_empty() || q.correct.iter().any(|c| c.trim().is_empty())
            }
            Kind::Fill => {
                q.correct.is_empty()
                    || q.correct
                        .iter()
                        .any(|c| c.split('|').all(|a| a.trim().is_empty()))
            }
        })
        .count()
}

fn points_tag(points_milli: i64) -> String {
    if points_milli <= 0 {
        return String::new();
    }
    let whole = points_milli / 1000;
    let frac = points_milli % 1000;
    if frac == 0 {
        format!("|diem={whole}")
    } else {
        let mut frac_s = format!("{frac:03}");
        while frac_s.ends_with('0') {
            frac_s.pop();
        }
        format!("|diem={whole}.{frac_s}")
    }
}

/// Xuất đề thành văn bản đúng cú pháp ô soạn đề để giáo viên sửa/bổ sung
/// đáp án rồi lưu thành bộ đề mới. `include_answers=false` thì không có
/// dấu `*`, không có đáp án điền khuyết/ghép nối/gợi ý chấm trong văn bản.
/// Ảnh giữ mốc `[[IMG:id]]` (ảnh thật đi kèm gói chia sẻ/bản lưu, không
/// nằm trong văn bản này).
pub fn exam_to_text(exam: &Exam, include_answers: bool) -> String {
    let source = if include_answers {
        exam.clone()
    } else {
        strip_exam_answers(exam)
    };
    let mut out = String::new();
    let mut open_group = String::new();
    let mut open_section = String::new();
    for (idx, q) in source.questions.iter().enumerate() {
        if q.section_id != open_section {
            if !open_group.is_empty() {
                out.push_str("[/GROUP]\n\n");
                open_group.clear();
            }
            open_section = q.section_id.clone();
            if let Some(section) = source.sections.iter().find(|x| x.id == q.section_id) {
                out.push_str(&format!(
                    "[PHAN{}] {}\n\n",
                    points_tag(section.points_milli),
                    section.title.trim()
                ));
            }
        }
        if q.group_id != open_group {
            if !open_group.is_empty() {
                out.push_str("[/GROUP]\n\n");
                open_group.clear();
            }
            if !q.group_id.is_empty() {
                if let Some(group) = source.groups.iter().find(|g| g.id == q.group_id) {
                    out.push_str("[GROUP] ");
                    out.push_str(group.text.trim());
                    out.push('\n');
                    open_group = q.group_id.clone();
                }
            }
        }
        let tag = match q.kind {
            Kind::Mcq => "MCQ",
            Kind::Multi => "MULTI",
            Kind::Matching => "MATCH",
            Kind::TrueFalse => "DS",
            Kind::Fill => "DIEN",
            Kind::Essay => "TL",
        };
        let mut text = q.text.trim().to_string();
        if q.kind == Kind::Fill {
            // ____ -> [[đáp án]] (hoặc [[ ]] khi không kèm đáp án) theo thứ tự.
            let mut rebuilt = String::new();
            let mut rest = text.as_str();
            let mut blank_idx = 0usize;
            while let Some(pos) = rest.find("____") {
                rebuilt.push_str(&rest[..pos]);
                let answer = q.correct.get(blank_idx).cloned().unwrap_or_default();
                if include_answers && !answer.trim().is_empty() {
                    rebuilt.push_str(&format!("[[{answer}]]"));
                } else {
                    rebuilt.push_str("[[ ]]");
                }
                blank_idx += 1;
                rest = &rest[pos + 4..];
            }
            rebuilt.push_str(rest);
            if blank_idx == 0 {
                // Đề dựng tay thiếu chỗ trống: thêm mốc để giáo viên điền.
                let answer = q.correct.first().cloned().unwrap_or_default();
                if include_answers && !answer.trim().is_empty() {
                    rebuilt.push_str(&format!(" [[{answer}]]"));
                } else {
                    rebuilt.push_str(" [[ ]]");
                }
            }
            text = rebuilt;
        }
        // Giữ nguyên "Câu n:" nếu nội dung đã có, tránh nhân đôi số câu.
        let lower = text.to_lowercase();
        let has_label = lower.starts_with("câu ") || lower.starts_with("cau ");
        if has_label {
            out.push_str(&format!("[{tag}{}] {}\n", points_tag(q.points_milli), text));
        } else {
            out.push_str(&format!(
                "[{tag}{}] Câu {}: {}\n",
                points_tag(q.points_milli),
                idx + 1,
                text
            ));
        }
        match q.kind {
            Kind::Mcq | Kind::Multi => {
                for (oid, otext) in &q.options {
                    let mark = if include_answers && q.correct.contains(oid) {
                        "*"
                    } else {
                        ""
                    };
                    out.push_str(&format!("{mark}{oid}. {}\n", otext.trim()));
                }
            }
            Kind::TrueFalse => {
                for (i, (oid, otext)) in q.options.iter().enumerate() {
                    let mark =
                        if include_answers && q.correct.get(i).map(|c| c == "1").unwrap_or(false) {
                            "*"
                        } else {
                            ""
                        };
                    out.push_str(&format!("{mark}{oid}) {}\n", otext.trim()));
                }
            }
            Kind::Matching => {
                if include_answers
                    && q.correct.len() == q.options.len()
                    && q.correct.iter().all(|c| !c.trim().is_empty())
                {
                    // Cặp trái = phải đúng; mục cột phải thừa (nhiễu) ghi
                    // thành dòng cột phải riêng để không mất khi nhập lại
                    // bằng cách hai cột + Đáp án.
                    let used: Vec<&str> = q.correct.iter().map(|c| c.as_str()).collect();
                    let extra: Vec<&(String, String)> = q
                        .right_options
                        .iter()
                        .filter(|(rid, _)| !used.contains(&rid.as_str()))
                        .collect();
                    if extra.is_empty() {
                        for (i, (_, ltext)) in q.options.iter().enumerate() {
                            let rtext = q
                                .right_options
                                .iter()
                                .find(|(rid, _)| rid == &q.correct[i])
                                .map(|(_, t)| t.trim())
                                .unwrap_or("");
                            out.push_str(&format!("{}. {} = {}\n", i + 1, ltext.trim(), rtext));
                        }
                    } else {
                        for (i, (_, ltext)) in q.options.iter().enumerate() {
                            out.push_str(&format!("{}. {}\n", i + 1, ltext.trim()));
                        }
                        for (rid, rtext) in &q.right_options {
                            out.push_str(&format!("{rid}. {}\n", rtext.trim()));
                        }
                        let pairs: Vec<String> = q
                            .correct
                            .iter()
                            .enumerate()
                            .map(|(i, c)| format!("{}-{c}", i + 1))
                            .collect();
                        out.push_str(&format!("Đáp án: {}\n", pairs.join(", ")));
                    }
                } else {
                    for (i, (_, ltext)) in q.options.iter().enumerate() {
                        out.push_str(&format!("{}. {}\n", i + 1, ltext.trim()));
                    }
                    for (rid, rtext) in &q.right_options {
                        out.push_str(&format!("{rid}. {}\n", rtext.trim()));
                    }
                }
            }
            Kind::Fill => {}
            Kind::Essay => {
                if include_answers {
                    if let Some(hint) = q.correct.first() {
                        if !hint.trim().is_empty() {
                            out.push_str(&format!("Gợi ý: {}\n", hint.trim()));
                        }
                    }
                }
            }
        }
        out.push('\n');
    }
    if !open_group.is_empty() {
        out.push_str("[/GROUP]\n");
    }
    out.trim_end().to_string() + "\n"
}

/// Dấu vân tay nội dung đề (không gồm id/tên/môn/khối): hai đề cùng câu
/// hỏi, phương án, đáp án, điểm, nhóm, ảnh thì cùng vân tay dù khác id.
/// Dùng để cảnh báo nhập trùng khi chia sẻ giữa các máy giáo viên.
pub fn exam_fingerprint(exam: &Exam) -> String {
    let mut canonical = String::new();
    for section in &exam.sections {
        canonical.push_str(&format!(
            "S\t{}\t{}\t{}\n",
            section.id,
            section.title.trim(),
            section.points_milli
        ));
    }
    for group in &exam.groups {
        canonical.push_str(&format!("G\t{}\t{}\n", group.id, group.text.trim()));
    }
    for image in &exam.images {
        canonical.push_str(&format!(
            "I\t{}\t{}\t{}\n",
            image.id, image.mime, image.data_b64
        ));
    }
    for q in &exam.questions {
        canonical.push_str(&format!(
            "Q\t{}\t{}\t{}\t{}\n",
            q.kind.code(),
            q.points_milli,
            q.group_id,
            q.text.trim()
        ));
        for (oid, otext) in &q.options {
            canonical.push_str(&format!("O\t{oid}\t{}\n", otext.trim()));
        }
        for (rid, rtext) in &q.right_options {
            canonical.push_str(&format!("R\t{rid}\t{}\n", rtext.trim()));
        }
        canonical.push_str(&format!("C\t{}\n", q.correct.join("\u{1f}")));
    }
    crate::crypto::hex_encode(&crate::crypto::sha256(canonical.as_bytes()))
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

    fn valid_practical_config() -> crate::practical::PracticalConfig {
        use crate::practical::*;
        PracticalConfig {
            enabled: true,
            instructions: "Làm BaiLam.docx và BangDiem.xlsx".into(),
            theory_points_milli: 5000,
            practical_points_milli: 5000,
            allowed_apps: vec!["word".into(), "excel".into()],
            autosave_secs: 60,
            required_files: vec![
                RequiredFile {
                    relative_path: "BaiLam.docx".into(),
                    min_bytes: 1,
                },
                RequiredFile {
                    relative_path: "BangDiem.xlsx".into(),
                    min_bytes: 1,
                },
            ],
            criteria: vec![
                PracticalCriterion {
                    id: "c1".into(),
                    label: "Word".into(),
                    max_milli: 2500,
                },
                PracticalCriterion {
                    id: "c2".into(),
                    label: "Excel".into(),
                    max_milli: 2500,
                },
            ],
            checks: vec![
                PracticalCheck {
                    id: "k1".into(),
                    criterion_id: "c1".into(),
                    label: "Tiêu đề".into(),
                    kind: "doc_heading_contains".into(),
                    relative_path: "BaiLam.docx".into(),
                    expected: "BÀI LÀM".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k2".into(),
                    criterion_id: "c1".into(),
                    label: "Bảng".into(),
                    kind: "doc_table_count".into(),
                    relative_path: "BaiLam.docx".into(),
                    expected: "1".into(),
                    points_milli: 500,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k3".into(),
                    criterion_id: "c2".into(),
                    label: "Sheet".into(),
                    kind: "sheet_exists".into(),
                    relative_path: "BangDiem.xlsx".into(),
                    sheet: "Diem".into(),
                    points_milli: 500,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k4".into(),
                    criterion_id: "c2".into(),
                    label: "Công thức".into(),
                    kind: "cell_formula_contains".into(),
                    relative_path: "BangDiem.xlsx".into(),
                    sheet: "Diem".into(),
                    cell: "D2".into(),
                    expected: "SUM".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k5".into(),
                    criterion_id: "c2".into(),
                    label: "Giá trị".into(),
                    kind: "cell_value".into(),
                    relative_path: "BangDiem.xlsx".into(),
                    sheet: "Diem".into(),
                    cell: "D2".into(),
                    expected: "30".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn practical_strict_validate_accepts_sample_config() {
        let config = valid_practical_config();
        let errors = validate_practical_config_strict(&config, &["DuLieu.xlsx".to_string()]);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn practical_strict_validate_blocks_bad_expected_counts_cells_and_sheets() {
        // Nội dung kỳ vọng rỗng.
        let mut config = valid_practical_config();
        config.checks[0].expected = "  ".into();
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(
            errors.iter().any(|e| e.contains("nội dung kỳ vọng")),
            "{errors:?}"
        );
        // Số lượng không phải số / âm / thập phân / 0.
        for bad in ["", "abc", "-1", "1.5", "0", "1 bảng"] {
            let mut config = valid_practical_config();
            config.checks[1].expected = bad.into();
            let errors = validate_practical_config_strict(&config, &[]);
            assert!(
                errors.iter().any(|e| e.contains("số nguyên dương")),
                "expected={bad:?}: {errors:?}"
            );
        }
        // Ô sai định dạng.
        for bad in [
            "", "2D", "D", "D0", "D02", "$D$2", "D2:E5", "XFE1", "A1048577",
        ] {
            let mut config = valid_practical_config();
            config.checks[4].cell = bad.into();
            let errors = validate_practical_config_strict(&config, &[]);
            assert!(
                errors.iter().any(|e| e.contains("địa chỉ ô")),
                "cell={bad:?}: {errors:?}"
            );
        }
        // Sheet rỗng / chứa ký tự cấm.
        for bad in ["", "  ", "Bang/Diem", "Diem:1", "[Diem]"] {
            let mut config = valid_practical_config();
            config.checks[4].sheet = bad.into();
            let errors = validate_practical_config_strict(&config, &[]);
            assert!(
                errors.iter().any(|e| e.contains("trang tính")),
                "sheet={bad:?}: {errors:?}"
            );
        }
    }

    #[test]
    fn practical_strict_validate_blocks_bad_required_files_and_points() {
        // Tên file bắt buộc rỗng.
        let mut config = valid_practical_config();
        config.required_files[0].relative_path = " ".into();
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(
            errors.iter().any(|e| e.contains("chưa nhập tên file")),
            "{errors:?}"
        );
        // Trùng tên không phân biệt hoa/thường.
        let mut config = valid_practical_config();
        config.required_files[1].relative_path = "bailam.DOCX".into();
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(errors.iter().any(|e| e.contains("trùng")), "{errors:?}");
        // File bắt buộc là file khóa Office/LibreOffice.
        for lock in ["~$iLam.docx", ".~lock.BaiLam.docx#"] {
            let mut config = valid_practical_config();
            config.required_files[0].relative_path = lock.into();
            let errors = validate_practical_config_strict(&config, &[]);
            assert!(
                errors.iter().any(|e| e.contains("file khóa")),
                "{lock}: {errors:?}"
            );
        }
        // File dữ liệu ban đầu trùng/rỗng.
        let config = valid_practical_config();
        let errors = validate_practical_config_strict(
            &config,
            &["DuLieu.xlsx".into(), "dulieu.XLSX".into(), " ".into()],
        );
        assert!(errors.iter().any(|e| e.contains("trùng")), "{errors:?}");
        assert!(
            errors.iter().any(|e| e.contains("chưa có tên file")),
            "{errors:?}"
        );
        // Điểm âm và tổng tiêu chí lệch điểm thực hành.
        let mut config = valid_practical_config();
        config.criteria[0].max_milli = -1000;
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(!errors.is_empty(), "{errors:?}");
        let mut config = valid_practical_config();
        config.practical_points_milli = 6000;
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(
            errors.iter().any(|e| e.contains("Tổng điểm tiêu chí")),
            "{errors:?}"
        );
        // Điểm kiểm tra âm.
        let mut config = valid_practical_config();
        config.checks[0].points_milli = -500;
        let errors = validate_practical_config_strict(&config, &[]);
        assert!(!errors.is_empty(), "{errors:?}");
    }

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
                    right_options: vec![],
                    group_id: String::new(),
                    section_id: String::new(),
                },
                Question {
                    id: "q1".into(),
                    kind: Kind::Mcq,
                    text: "Hỏi?".into(),
                    options: vec![("A".into(), "x".into())],
                    correct: vec!["Z".into()],
                    points_milli: 0,
                    ..Default::default()
                },
            ],
            ..Default::default()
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
        // Bài làm trước được kèm theo dưới dạng token mờ, không lộ mã gốc.
        let token_c = option_token(42, "q1", "C");
        assert!(
            payload.contains(&format!("\"values\":[\"{token_c}\"]")),
            "{payload}"
        );
        for orig in ["A", "B", "C", "D", "a", "b", "c", "d"] {
            assert!(
                !payload.contains(&format!("\"id\":\"{orig}\"")),
                "payload lộ mã phương án gốc {orig}: {payload}"
            );
        }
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
                ..Default::default()
            }],
            ..Default::default()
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
        assert!(
            payload.contains(&format!("\"{}:D\"", option_token(42, "q2", "a"))),
            "{payload}"
        );
        assert!(!payload.contains("\"a:D\""), "{payload}");
        assert!(payload.contains("\"1=ROM\""), "{payload}");
        assert!(payload.contains("Chỗ trống 2"), "{payload}");
        assert!(!payload.contains("Read Only Memory"), "{payload}");
    }

    #[test]
    fn phan_mem_cung_tram_not_section_heading() {
        let text = "[MCQ] Câu 1: Chọn phát biểu đúng.\nPhần mềm là chương trình chạy trên máy tính, được 1 điểm thưởng nếu chọn đúng.\n*A. Đúng  B. Sai\n[TL] Câu 2: Trình bày.\nPhần cứng gồm các thiết bị vật lí.\nPhần trăm học sinh đạt yêu cầu tăng lên.\nPhần tử đầu tiên của danh sách là gì?\n";
        let exam = parse_exam_text("de-phan-mem", "t", "Tin học", "7", text).unwrap();
        assert!(exam.sections.is_empty(), "{:?}", exam.sections);
        assert_eq!(exam.questions.len(), 2);
    }
    #[test]
    fn sections_points_shuffle_essay_last_and_roundtrip() {
        let text="[PHAN|diem=6] Phần I. Trắc nghiệm\n[MCQ|diem=2] Câu 1: A?\n*A. Đúng  B. Sai\n[MCQ] Câu 2: B?\n*A. Đúng  B. Sai\n[MCQ] Câu 3: C?\n*A. Đúng  B. Sai\n[PHAN|diem=4] Phần II. Tự luận\n[TL] Câu 4: Trình bày một.\n[TL] Câu 5: Trình bày hai.\n";
        let exam = parse_exam_text("de-phan", "t", "Tin học", "7", text).unwrap();
        assert_eq!(exam.sections.len(), 2);
        assert_eq!(
            exam.questions
                .iter()
                .map(|q| q.points_milli)
                .collect::<Vec<_>>(),
            vec![2000, 2000, 2000, 2000, 2000]
        );
        assert!(
            validate_exam(&exam).is_empty(),
            "{:?}",
            validate_exam(&exam)
        );
        for seed in 0..80u64 {
            let order = question_display_order(&exam, seed);
            assert_eq!(
                &order[3..],
                &[3, 4],
                "tự luận phải cuối, seed {seed}: {order:?}"
            );
            assert!(order[..3].iter().all(|i| *i < 3));
        }
        let restored = deserialize_exam(&serialize_exam(&exam)).unwrap();
        assert_eq!(restored.sections, exam.sections);
        assert_eq!(restored.questions[4].section_id, "s2");
        let rendered = exam_to_text(&exam, true);
        assert!(
            rendered.contains("[PHAN|diem=6] Phần I. Trắc nghiệm"),
            "{rendered}"
        );
        let errors = parse_exam_text(
            "bad",
            "t",
            "s",
            "7",
            "[PHAN|diem=5] Phần I\n[MCQ] Câu 1: A?\n*A. Đúng  B. Sai\n",
        )
        .unwrap_err()
        .join(" | ");
        assert!(errors.contains("Tổng điểm các phần"), "{errors}");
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

    const SAMPLE2: &str = "\
[MULTI|diem=2] Câu 1: Thiết bị nào là bộ nhớ trong?
*A. RAM  B. Ổ cứng  *C. ROM  D. Màn hình

[MATCH|diem=2] Câu 2: Ghép thiết bị với chức năng.
1. CPU = Bộ xử lý trung tâm
2. RAM = Bộ nhớ tạm
3. Chuột = Thiết bị nhập

[GROUP] Đọc đoạn văn: Mạng LAN kết nối các máy trong một phòng.
[[IMG:img1]]
[MCQ|diem=1] Câu 3: LAN kết nối các máy ở đâu?
A. Toàn cầu  *B. Một phòng  C. Vệ tinh
[MCQ|diem=1] Câu 4: Đoạn văn nhắc tới loại mạng nào?
*A. LAN  B. WAN
[/GROUP]

[MCQ|diem=1] Câu 5: Câu lẻ ngoài nhóm?
*A. Đúng  B. Sai
";

    fn sample2() -> Exam {
        // PNG 1x1 hợp lệ tối thiểu (chữ ký + IHDR rỗng vẫn qua kiểm tra
        // byte đầu; nội dung thật do Word trích).
        let png = base64_encode(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0]);
        parse_exam_text_with_images(
            "de2",
            "Kiểm tra đợt 2",
            "Tin học",
            "7",
            SAMPLE2,
            vec![ExamImage {
                id: "img1".into(),
                mime: "image/png".into(),
                data_b64: png,
            }],
        )
        .unwrap()
    }

    #[test]
    fn parse_multi_matching_group_and_image() {
        let exam = sample2();
        assert_eq!(exam.questions.len(), 5);
        let multi = &exam.questions[0];
        assert_eq!(multi.kind, Kind::Multi);
        assert_eq!(multi.correct, vec!["A", "C"]);
        let matching = &exam.questions[1];
        assert_eq!(matching.kind, Kind::Matching);
        assert_eq!(matching.options.len(), 3);
        assert_eq!(matching.options[0], ("1".into(), "CPU".into()));
        assert_eq!(matching.right_options[1], ("b".into(), "Bộ nhớ tạm".into()));
        assert_eq!(matching.correct, vec!["a", "b", "c"]);
        assert_eq!(exam.groups.len(), 1);
        assert!(exam.groups[0].text.contains("Mạng LAN"));
        assert!(exam.groups[0].text.contains("[[IMG:img1]]"));
        assert_eq!(exam.questions[2].group_id, "g1");
        assert_eq!(exam.questions[3].group_id, "g1");
        assert_eq!(exam.questions[4].group_id, "");
        assert_eq!(exam.images.len(), 1);
    }

    #[test]
    fn parse_matching_two_columns_with_answer_line_and_multi_answer_line() {
        let text = "\
[MATCH] Câu 1: Ghép nối.
1. CPU
2. RAM
a. Bộ nhớ tạm
b. Bộ xử lý trung tâm
Đáp án: 1-b, 2-a
[MULTI] Câu 2: Chọn các số chẵn.
A. 1  B. 2  C. 3  D. 4
Đáp án: B, D
Câu 3: Không thẻ, đánh dấu hai đáp án.
*A. Một  B. Hai  *C. Ba
";
        let exam = parse_exam_text("d", "t", "s", "7", text).unwrap();
        assert_eq!(exam.questions[0].correct, vec!["b", "a"]);
        assert_eq!(exam.questions[1].correct, vec!["B", "D"]);
        assert_eq!(exam.questions[2].kind, Kind::Multi);
        assert_eq!(exam.questions[2].correct, vec!["A", "C"]);
    }

    #[test]
    fn grade_multi_partial_and_matching_per_pair() {
        let exam = sample2();
        let ans = |qid: &str, values: &[&str]| Answer {
            qid: qid.into(),
            values: values.iter().map(|v| v.to_string()).collect(),
            text: String::new(),
        };
        // Multi 2 điểm, đúng A,C: chọn A,C trọn; A một nửa; A,B,C trừ sai
        // còn một nửa; chọn hết A,B,C,D còn 0; chỉ sai 0.
        let g = grade(&exam, &[ans("q1", &["A", "C"])]);
        assert_eq!(g.per_question[0], ("q1".into(), 2000, 2000, Some(true)));
        let g = grade(&exam, &[ans("q1", &["A"])]);
        assert_eq!(g.per_question[0].1, 1000);
        let g = grade(&exam, &[ans("q1", &["A", "B", "C"])]);
        assert_eq!(g.per_question[0].1, 1000);
        let g = grade(&exam, &[ans("q1", &["A", "B", "C", "D"])]);
        assert_eq!(g.per_question[0].1, 0);
        let g = grade(&exam, &[ans("q1", &["B", "D"])]);
        assert_eq!(g.per_question[0].1, 0);
        // Matching 2 điểm 3 cặp: đúng 2 cặp.
        let g = grade(&exam, &[ans("q2", &["1=a", "2=c", "3=c"])]);
        assert_eq!(g.per_question[1].1, 2000 * 2 / 3);
        assert_eq!(g.per_question[1].3, Some(false));
        let g = grade(&exam, &[ans("q2", &["a", "b", "c"])]);
        assert_eq!(g.per_question[1].3, Some(true));
    }

    #[test]
    fn group_questions_stay_together_when_shuffled() {
        let exam = sample2();
        for seed in 0..50u64 {
            let order = question_display_order(&exam, seed);
            assert_eq!(order.len(), 5);
            let pos3 = order.iter().position(|&i| i == 2).unwrap();
            let pos4 = order.iter().position(|&i| i == 3).unwrap();
            assert_eq!(pos4, pos3 + 1, "seed {seed}: nhóm bị tách {order:?}");
        }
        // Đề đợt 1 không nhóm: thứ tự vẫn là hoán vị đầy đủ.
        let old = parse_exam_text("d", "t", "s", "7", SAMPLE).unwrap();
        let mut order = question_display_order(&old, 42);
        order.sort_unstable();
        assert_eq!(order, vec![0, 1, 2, 3]);
    }

    #[test]
    fn student_payload_matching_tokens_hide_mapping_and_translate_back() {
        let exam = sample2();
        let payload = student_payload_json(&exam, 7, &[]);
        assert!(payload.contains("\"kind\":\"multi\""), "{payload}");
        assert!(payload.contains("\"kind\":\"matching\""), "{payload}");
        assert!(payload.contains("\"groups\":[{"), "{payload}");
        assert!(payload.contains("\"images\":[{"), "{payload}");
        assert!(payload.contains("[[IMG:img1]]"), "{payload}");
        // Mã phải gốc a/b/c không xuất hiện làm id cột phải.
        assert!(
            !payload.contains("\"right_options\":[{\"id\":\"a\""),
            "{payload}"
        );
        let token_a = matching_token(7, "q2", "a");
        assert!(payload.contains(&token_a), "{payload}");
        assert!(!payload.contains("correct"), "{payload}");
        // Bài làm bằng token dịch về mã gốc rồi chấm trọn.
        let student_answers = vec![Answer {
            qid: "q2".into(),
            values: vec![
                format!(
                    "{}={}",
                    option_token(7, "q2", "1"),
                    matching_token(7, "q2", "a")
                ),
                format!(
                    "{}={}",
                    option_token(7, "q2", "2"),
                    matching_token(7, "q2", "b")
                ),
                format!(
                    "{}={}",
                    option_token(7, "q2", "3"),
                    matching_token(7, "q2", "c")
                ),
            ],
            text: String::new(),
        }];
        let translated = translate_matching_answers(&exam, 7, &student_answers);
        assert_eq!(translated[0].values, vec!["1=a", "2=b", "3=c"]);
        assert_eq!(grade(&exam, &translated).per_question[1].3, Some(true));
        // Token của seed khác không dịch được thành đáp án đúng.
        let wrong = translate_matching_answers(&exam, 8, &student_answers);
        assert_ne!(grade(&exam, &wrong).per_question[1].3, Some(true));
    }

    #[test]
    fn student_payload_option_tokens_hide_original_and_grade() {
        // MCQ (q1, đáp án C) + Đúng/Sai (q2) của SAMPLE; Multi (q1, A+C)
        // của sample2. Token phải khác nhau theo câu/seed và không chứa
        // mã gốc; bài làm bằng token dịch về mã gốc rồi chấm đúng, còn mã
        // gốc gửi thẳng hay token seed khác thì không chấm đúng.
        let exam = parse_exam_text("de1", "Kiểm tra", "Tin học", "7", SAMPLE).unwrap();
        let seed = 12345;
        let payload = student_payload_json(&exam, seed, &[]);
        for orig in ["A", "B", "C", "D", "a", "b", "c", "d"] {
            assert!(
                !payload.contains(&format!("\"id\":\"{orig}\"")),
                "payload lộ mã gốc {orig}: {payload}"
            );
        }
        assert!(
            payload.contains(&option_token(seed, "q1", "C")),
            "{payload}"
        );
        assert_ne!(option_token(seed, "q1", "C"), option_token(seed, "q2", "c"));
        assert_ne!(
            option_token(seed, "q1", "C"),
            option_token(seed + 1, "q1", "C")
        );

        let token_answers = vec![
            Answer {
                qid: "q1".into(),
                values: vec![option_token(seed, "q1", "C")],
                text: String::new(),
            },
            Answer {
                qid: "q2".into(),
                values: vec![
                    format!("{}:D", option_token(seed, "q2", "a")),
                    format!("{}:S", option_token(seed, "q2", "b")),
                    format!("{}:D", option_token(seed, "q2", "c")),
                    format!("{}:S", option_token(seed, "q2", "d")),
                ],
                text: String::new(),
            },
        ];
        let translated = translate_student_answers(&exam, seed, &token_answers);
        assert_eq!(translated[0].values, vec!["C"]);
        assert_eq!(translated[1].values, vec!["a:D", "b:S", "c:D", "d:S"]);
        let g = grade(&exam, &translated);
        assert_eq!(g.per_question[0].3, Some(true));
        assert_eq!(g.per_question[1].3, Some(true));

        // Mã gốc gửi thẳng không được cho qua.
        let raw_answers = vec![
            Answer {
                qid: "q1".into(),
                values: vec!["C".into()],
                text: String::new(),
            },
            Answer {
                qid: "q2".into(),
                values: vec!["a:D".into(), "b:S".into(), "c:D".into(), "d:S".into()],
                text: String::new(),
            },
        ];
        let g_raw = grade(&exam, &translate_student_answers(&exam, seed, &raw_answers));
        assert_ne!(g_raw.per_question[0].3, Some(true));
        assert_ne!(g_raw.per_question[1].3, Some(true));
        // Token của seed khác cũng không chấm đúng.
        let g_wrong = grade(
            &exam,
            &translate_student_answers(&exam, seed + 1, &token_answers),
        );
        assert_ne!(g_wrong.per_question[0].3, Some(true));
        assert_ne!(g_wrong.per_question[1].3, Some(true));

        // Nhiều đáp án đúng: token của A và C.
        let exam2 = sample2();
        let multi = vec![Answer {
            qid: "q1".into(),
            values: vec![option_token(seed, "q1", "A"), option_token(seed, "q1", "C")],
            text: String::new(),
        }];
        let translated2 = translate_student_answers(&exam2, seed, &multi);
        assert_eq!(translated2[0].values, vec!["A", "C"]);
        assert_eq!(grade(&exam2, &translated2).per_question[0].3, Some(true));
        // Bài đã lưu (mã gốc) gửi lại để khôi phục cũng phải thành token.
        let stored = vec![Answer {
            qid: "q1".into(),
            values: vec!["A".into(), "C".into()],
            text: String::new(),
        }];
        let payload2 = student_payload_json(&exam2, seed, &stored);
        assert!(
            !payload2.contains(&format!("\"values\":[\"A\",\"C\"]")),
            "prior lộ mã gốc: {payload2}"
        );
    }

    #[test]
    fn serialize_v2_roundtrip_and_v1_still_readable() {
        let exam = sample2();
        let stored = serialize_exam(&exam);
        assert!(stored.starts_with("QLPM-EXAM\t2\n"));
        assert_eq!(deserialize_exam(&stored).unwrap(), exam);
        // File đợt 1 (phiên bản 1, không nhóm/ảnh/cột phải).
        let v1 = "QLPM-EXAM\t1\nexam\tde1\tKiểm tra\tTin học\t7\nq\tq1\tmcq\t500\tThủ đô?\t2\tA\tHuế\tB\tHà Nội\t1\tB\n";
        let old = deserialize_exam(v1).unwrap();
        assert_eq!(old.questions.len(), 1);
        assert_eq!(old.questions[0].correct, vec!["B"]);
        assert!(old.groups.is_empty() && old.images.is_empty());
        assert!(validate_exam(&old).is_empty());
    }

    #[test]
    fn validate_images_and_group_errors() {
        // Mốc ảnh không có ảnh + ảnh thừa không dùng + mime giả.
        let mut exam = sample2();
        exam.images[0].mime = "image/jpeg".into();
        let errors = validate_exam(&exam);
        assert!(
            errors.iter().any(|e| e.contains("dữ liệu thật")),
            "{errors:?}"
        );
        let mut exam = sample2();
        exam.images.clear();
        let errors = validate_exam(&exam);
        assert!(
            errors.iter().any(|e| e.contains("[[IMG:img1]]")),
            "{errors:?}"
        );
        // Ảnh quá nặng.
        let mut exam = sample2();
        exam.images[0].data_b64 = base64_encode(&{
            let mut data = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            data.resize(MAX_IMAGE_BYTES + 1, 0);
            data
        });
        let errors = validate_exam(&exam);
        assert!(
            errors.iter().any(|e| e.contains("vượt giới hạn")),
            "{errors:?}"
        );
        // Nhóm không đóng / không câu.
        let errors = parse_exam_text(
            "d",
            "t",
            "s",
            "7",
            "[GROUP] Đoạn văn.\n[MCQ] Câu 1: Hỏi?\nA. x  *B. y\n",
        )
        .unwrap_err();
        assert!(errors.iter().any(|e| e.contains("[/GROUP]")), "{errors:?}");
        // Multi chỉ một đáp án, matching thiếu đáp án.
        let errors = parse_exam_text(
            "d",
            "t",
            "s",
            "7",
            "[MULTI] Câu 1: Hỏi?\n*A. x  B. y\n[MATCH] Câu 2: Ghép.\n1. CPU\n2. RAM\na. Tạm\nb. Xử lý\n",
        )
        .unwrap_err();
        assert!(
            errors.iter().any(|e| e.contains("ít nhất 2 đáp án")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("chưa có đáp án ghép")),
            "{errors:?}"
        );
    }

    #[test]
    fn describe_correct_and_answer_for_appeal() {
        let exam = sample2();
        assert!(describe_correct(&exam.questions[0]).contains("A. RAM"));
        assert!(describe_correct(&exam.questions[1]).contains("CPU → Bộ xử lý"));
        let answer = Answer {
            qid: "q2".into(),
            values: vec!["1=b".into()],
            text: String::new(),
        };
        let described = describe_answer(&exam.questions[1], Some(&answer));
        assert!(described.contains("CPU → Bộ nhớ tạm"), "{described}");
        assert!(described.contains("chưa ghép"), "{described}");
        assert_eq!(describe_answer(&exam.questions[0], None), "(chưa làm)");
    }

    #[test]
    fn base64_roundtrip_and_rejects_garbage() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0u8, 255, 128, 7]] {
            if data.is_empty() {
                assert_eq!(base64_decode(""), None);
                continue;
            }
            assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        }
        assert_eq!(base64_decode("!!!="), None);
        assert_eq!(base64_decode("abc"), None);
    }
    #[test]
    fn strip_answers_and_exam_to_text_roundtrip() {
        let text = "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n\
                    [DIEN|diem=1] Câu 2: Bộ nhớ chỉ đọc là [[ROM|Read Only Memory]].\n\
                    [MATCH|diem=2] Câu 3: Ghép nối.\n1. CPU = Bộ xử lý\n2. RAM = Bộ nhớ tạm\n\
                    [DS|diem=1] Câu 4: Nhận định:\n*a) Đúng ý này.  b) Sai ý kia.\n\
                    [TL|diem=2] Câu 5: Trình bày.\nGợi ý: ý chính bí mật.\n";
        let exam = parse_exam_text("e1", "Đề", "Tin học", "7", text).unwrap();
        let stripped = strip_exam_answers(&exam);
        assert_eq!(exam_missing_answers(&stripped), 4);
        let stripped_text = exam_to_text(&stripped, false);
        assert!(!stripped_text.contains("*B"), "{stripped_text}");
        assert!(!stripped_text.contains("ROM"), "{stripped_text}");
        assert!(!stripped_text.contains("ý chính bí mật"), "{stripped_text}");
        assert!(stripped_text.contains("[[ ]]"), "{stripped_text}");
        assert!(!validate_exam(&stripped).is_empty());
        // Văn bản kèm đáp án nhập lại được và cùng vân tay nội dung.
        let full_text = exam_to_text(&exam, true);
        let reparsed = parse_exam_text("e2", "Đề", "Tin học", "7", &full_text).unwrap();
        assert_eq!(exam_fingerprint(&exam), exam_fingerprint(&reparsed));
        // Khác id/tên vẫn cùng vân tay; đổi đáp án thì khác.
        let mut renamed = exam.clone();
        renamed.id = "khac".into();
        renamed.title = "Tên khác".into();
        assert_eq!(exam_fingerprint(&exam), exam_fingerprint(&renamed));
        renamed.questions[0].correct = vec!["A".into()];
        assert_ne!(exam_fingerprint(&exam), exam_fingerprint(&renamed));
        // Cột phải ghép nối sau khi gỡ đáp án không còn đúng thứ tự cặp
        // 1-a/2-b của đề gốc.
        let right_texts: Vec<&str> = stripped.questions[2]
            .right_options
            .iter()
            .map(|(_, t)| t.as_str())
            .collect();
        assert_ne!(right_texts, vec!["Bộ xử lý", "Bộ nhớ tạm"]);
    }

    #[test]
    fn parse_answer_key_table_at_end() {
        let exam = parse_exam_text(
            "e1",
            "Đề",
            "Tin học",
            "7",
            "Câu 1: Thủ đô?\nA. Huế  B. Hà Nội\n[MULTI] Câu 2: Chọn.\nA. RAM  B. Ổ cứng  C. ROM\nBẢNG ĐÁP ÁN\nCâu\tĐáp án\n1\tB\n2\tAC\n",
        )
        .unwrap();
        assert_eq!(exam.questions[0].correct, vec!["B"]);
        assert_eq!(exam.questions[1].correct, vec!["A", "C"]);
    }
}
