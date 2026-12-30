//! Thi thực hành hỗn hợp (đợt 3): cấu hình phần thực hành, kiểm tra tự
//! động các yêu cầu chắc chắn trong file Word/Excel/PowerPoint/Scratch/
//! LibreOffice và mô hình tiêu chí để giáo viên quyết định điểm cuối.
//!
//! Kiểm tra tự động chỉ kết luận những điều đọc được chắc chắn từ cấu
//! trúc file (đủ file đúng tên, trang tính, giá trị/công thức/định dạng
//! cơ bản, tiêu đề/bảng/hình/danh sách). Điểm tự động là điểm gợi ý theo
//! từng tiêu chí; giáo viên chấm tiêu chí mới là điểm thực hành cuối.
//! Module không phụ thuộc crate nén ngoài: đọc ZIP (stored/deflate) bằng
//! bộ giải nén DEFLATE giới hạn dung lượng ở cuối file, chống zip bomb.

use crate::crypto::{hex_encode, sha256};
use std::collections::{HashMap, HashSet};

pub const MAX_PRACTICAL_FILES: usize = 200;
pub const MAX_PRACTICAL_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_PRACTICAL_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_STARTER_TOTAL_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_ZIP_ENTRY_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ZIP_TOTAL_BYTES: usize = 64 * 1024 * 1024;

pub const PRACTICAL_APPS: &[(&str, &str)] = &[
    ("word", "Microsoft Word"),
    ("excel", "Microsoft Excel"),
    ("powerpoint", "Microsoft PowerPoint"),
    ("scratch", "Scratch 3"),
    ("libreoffice_writer", "LibreOffice Writer"),
    ("libreoffice_calc", "LibreOffice Calc"),
    ("libreoffice_impress", "LibreOffice Impress"),
];

pub fn practical_app_label(code: &str) -> Option<&'static str> {
    PRACTICAL_APPS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, label)| *label)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequiredFile {
    pub relative_path: String,
    pub min_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StarterFileMeta {
    pub relative_path: String,
    pub size: u64,
    pub sha256_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PracticalCriterion {
    pub id: String,
    pub label: String,
    pub max_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PracticalCheck {
    pub id: String,
    pub criterion_id: String,
    pub label: String,
    pub kind: String,
    pub relative_path: String,
    pub sheet: String,
    pub cell: String,
    pub expected: String,
    pub points_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticalConfig {
    pub enabled: bool,
    pub instructions: String,
    /// Điểm tối đa phần lý thuyết sau khi quy đổi từ thang đề gốc.
    pub theory_points_milli: i64,
    /// Điểm tối đa phần thực hành; bằng tổng điểm tiêu chí.
    pub practical_points_milli: i64,
    pub allowed_apps: Vec<String>,
    pub lock_internet: bool,
    pub lock_usb: bool,
    pub block_other_apps: bool,
    pub autosave_secs: u32,
    pub required_files: Vec<RequiredFile>,
    pub starter_files: Vec<StarterFileMeta>,
    pub criteria: Vec<PracticalCriterion>,
    pub checks: Vec<PracticalCheck>,
}

impl Default for PracticalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            instructions: String::new(),
            theory_points_milli: 10_000,
            practical_points_milli: 0,
            allowed_apps: Vec::new(),
            lock_internet: true,
            lock_usb: true,
            block_other_apps: true,
            autosave_secs: 60,
            required_files: Vec::new(),
            starter_files: Vec::new(),
            criteria: Vec::new(),
            checks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticalFileData {
    pub relative_path: String,
    pub data: Vec<u8>,
}

impl PracticalFileData {
    pub fn sha256_hex(&self) -> String {
        hex_encode(&sha256(&self.data))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticalCheckResult {
    pub check_id: String,
    pub criterion_id: String,
    pub label: String,
    pub passed: bool,
    pub detail: String,
    pub points_milli: i64,
    pub max_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PracticalEvaluation {
    pub complete: bool,
    pub missing_files: Vec<String>,
    pub present_files: Vec<String>,
    pub results: Vec<PracticalCheckResult>,
    /// Điểm tự động gợi ý, đã chặn theo điểm tối đa từng tiêu chí.
    pub auto_milli: i64,
    pub auto_by_criterion: Vec<(String, i64)>,
}

pub fn normalize_relative_path(raw: &str) -> Result<String, String> {
    let raw = raw.trim().replace('\\', "/");
    if raw.is_empty() || raw.starts_with('/') || raw.contains(':') {
        return Err(format!("Đường dẫn file thực hành không hợp lệ: '{raw}'"));
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".."
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
            || part.ends_with('.')
            || part.ends_with(' ')
        {
            return Err(format!(
                "Tên file/thư mục thực hành không an toàn: '{part}'"
            ));
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ) {
            return Err(format!("Tên file '{part}' trùng tên thiết bị Windows."));
        }
        parts.push(part.to_string());
    }
    if parts.is_empty() || parts.len() > 8 || parts.join("/").chars().count() > 240 {
        return Err(format!(
            "Đường dẫn file thực hành quá dài hoặc trống: '{raw}'"
        ));
    }
    Ok(parts.join("/"))
}

pub fn validate_practical_config(config: &PracticalConfig) -> Vec<String> {
    let mut errors = Vec::new();
    if !config.enabled {
        return errors;
    }
    if config.theory_points_milli < 0 || config.theory_points_milli > 100_000 {
        errors.push("Điểm phần lý thuyết phải từ 0 đến 100.".into());
    }
    if config.practical_points_milli <= 0 || config.practical_points_milli > 100_000 {
        errors.push("Điểm phần thực hành phải lớn hơn 0 và không quá 100.".into());
    }
    if config.allowed_apps.is_empty() {
        errors.push("Thầy chọn ít nhất một ứng dụng được phép mở khi thi thực hành.".into());
    }
    let mut apps = HashSet::new();
    for app in &config.allowed_apps {
        if practical_app_label(app).is_none() {
            errors.push(format!("Ứng dụng thực hành không hỗ trợ: {app}"));
        }
        if !apps.insert(app.to_ascii_lowercase()) {
            errors.push(format!("Ứng dụng {app} bị chọn trùng."));
        }
    }
    if !(15..=600).contains(&config.autosave_secs) {
        errors.push("Chu kỳ tự sao lưu phải từ 15 đến 600 giây.".into());
    }
    if config.required_files.is_empty() {
        errors.push("Thầy nhập ít nhất một file bài làm bắt buộc đúng tên.".into());
    }
    if config.required_files.len() > MAX_PRACTICAL_FILES {
        errors.push("Quá nhiều file bắt buộc.".into());
    }
    let mut required = HashSet::new();
    for file in &config.required_files {
        match normalize_relative_path(&file.relative_path) {
            Ok(path) => {
                if !required.insert(path.to_ascii_lowercase()) {
                    errors.push(format!("File bắt buộc bị trùng: {path}"));
                }
            }
            Err(e) => errors.push(e),
        }
    }
    let starter_total: u64 = config.starter_files.iter().map(|f| f.size).sum();
    if starter_total > MAX_STARTER_TOTAL_BYTES {
        errors.push(format!(
            "Tổng file dữ liệu ban đầu vượt {} MB.",
            MAX_STARTER_TOTAL_BYTES / 1024 / 1024
        ));
    }
    let mut starters = HashSet::new();
    for file in &config.starter_files {
        match normalize_relative_path(&file.relative_path) {
            Ok(path) => {
                if !starters.insert(path.to_ascii_lowercase()) {
                    errors.push(format!("File dữ liệu ban đầu bị trùng: {path}"));
                }
            }
            Err(e) => errors.push(e),
        }
        if file.size > MAX_STARTER_TOTAL_BYTES || file.sha256_hex.len() != 64 {
            errors.push(format!(
                "File dữ liệu '{}' thiếu kiểm chứng SHA-256.",
                file.relative_path
            ));
        }
    }
    if config.criteria.is_empty() {
        errors.push("Thầy nhập ít nhất một tiêu chí chấm thực hành.".into());
    }
    let mut criterion_ids = HashSet::new();
    let mut criteria_total = 0i64;
    for criterion in &config.criteria {
        if criterion.id.trim().is_empty() || criterion.label.trim().is_empty() {
            errors.push("Tiêu chí chấm thực hành thiếu mã hoặc tên.".into());
        }
        if !criterion_ids.insert(criterion.id.clone()) {
            errors.push(format!("Mã tiêu chí bị trùng: {}", criterion.id));
        }
        if criterion.max_milli <= 0 {
            errors.push(format!(
                "Tiêu chí '{}' phải có điểm tối đa lớn hơn 0.",
                criterion.label
            ));
        }
        criteria_total += criterion.max_milli;
    }
    if criteria_total != config.practical_points_milli {
        errors.push(format!(
            "Tổng điểm tiêu chí ({}) phải bằng điểm phần thực hành ({}).",
            criteria_total as f64 / 1000.0,
            config.practical_points_milli as f64 / 1000.0
        ));
    }
    let mut check_ids = HashSet::new();
    let mut check_points: HashMap<String, i64> = HashMap::new();
    for check in &config.checks {
        if !check_ids.insert(check.id.clone()) || check.id.trim().is_empty() {
            errors.push(format!("Mã kiểm tra tự động bị trùng/trống: {}", check.id));
        }
        if !criterion_ids.contains(&check.criterion_id) {
            errors.push(format!(
                "Kiểm tra '{}' gắn tiêu chí không tồn tại.",
                check.label
            ));
        }
        if check.points_milli <= 0 {
            errors.push(format!(
                "Kiểm tra '{}' phải có điểm lớn hơn 0.",
                check.label
            ));
        }
        if !is_known_check_kind(&check.kind) {
            errors.push(format!(
                "Loại kiểm tra tự động không hỗ trợ: {}",
                check.kind
            ));
        }
        if let Err(e) = normalize_relative_path(&check.relative_path) {
            errors.push(e);
        }
        *check_points.entry(check.criterion_id.clone()).or_default() += check.points_milli;
    }
    for criterion in &config.criteria {
        let points = check_points.get(&criterion.id).copied().unwrap_or(0);
        if points > criterion.max_milli {
            errors.push(format!(
                "Tổng điểm kiểm tra tự động của tiêu chí '{}' vượt điểm tối đa tiêu chí.",
                criterion.label
            ));
        }
    }
    errors
}

pub fn is_known_check_kind(kind: &str) -> bool {
    matches!(
        kind,
        "file_exists"
            | "file_min_bytes"
            | "sheet_exists"
            | "cell_value"
            | "cell_formula_contains"
            | "cell_format_contains"
            | "doc_contains"
            | "doc_heading_contains"
            | "doc_table_count"
            | "doc_image_count"
            | "doc_list_count"
            | "ppt_slide_count"
            | "ppt_contains"
            | "scratch_contains"
            | "text_contains"
    )
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}
fn unesc(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

pub fn serialize_practical_config(config: &PracticalConfig) -> String {
    let mut out = String::from("QLPM_PRACTICAL_V1\n");
    out.push_str(&format!(
        "config\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        config.enabled as u8,
        esc(&config.instructions),
        config.theory_points_milli,
        config.practical_points_milli,
        esc(&config.allowed_apps.join(",")),
        config.lock_internet as u8,
        config.lock_usb as u8,
        config.block_other_apps as u8,
        config.autosave_secs
    ));
    for f in &config.required_files {
        out.push_str(&format!(
            "required\t{}\t{}\n",
            esc(&f.relative_path),
            f.min_bytes
        ));
    }
    for f in &config.starter_files {
        out.push_str(&format!(
            "starter\t{}\t{}\t{}\n",
            esc(&f.relative_path),
            f.size,
            esc(&f.sha256_hex)
        ));
    }
    for c in &config.criteria {
        out.push_str(&format!(
            "criterion\t{}\t{}\t{}\n",
            esc(&c.id),
            esc(&c.label),
            c.max_milli
        ));
    }
    for c in &config.checks {
        out.push_str(&format!(
            "check\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&c.id),
            esc(&c.criterion_id),
            esc(&c.label),
            esc(&c.kind),
            esc(&c.relative_path),
            esc(&c.sheet),
            esc(&c.cell),
            esc(&c.expected),
            c.points_milli
        ));
    }
    out
}

/// Cấu hình gửi xuống máy học sinh: bỏ tiêu chí và kiểm tra tự động
/// (chứa đáp án kỳ vọng). Agent chỉ cần app được phép, file bắt buộc,
/// file dữ liệu ban đầu, khóa và chu kỳ sao lưu.
pub fn serialize_practical_student_config(config: &PracticalConfig) -> String {
    let mut student = config.clone();
    student.criteria.clear();
    student.checks.clear();
    serialize_practical_config(&student)
}

pub fn deserialize_practical_config(text: &str) -> Result<PracticalConfig, String> {
    let mut lines = text.lines();
    if lines.next() != Some("QLPM_PRACTICAL_V1") {
        return Err("Cấu hình thực hành sai phiên bản.".into());
    }
    let mut config = PracticalConfig::default();
    let mut seen = false;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<String> = line.split('\t').map(unesc).collect();
        match f.first().map(|s| s.as_str()) {
            Some("config") if f.len() >= 10 => {
                seen = true;
                config.enabled = f[1] == "1";
                config.instructions = f[2].clone();
                config.theory_points_milli = f[3].parse().map_err(|_| "Điểm lý thuyết hỏng")?;
                config.practical_points_milli = f[4].parse().map_err(|_| "Điểm thực hành hỏng")?;
                config.allowed_apps = f[5]
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.trim().to_string())
                    .collect();
                config.lock_internet = f[6] == "1";
                config.lock_usb = f[7] == "1";
                config.block_other_apps = f[8] == "1";
                config.autosave_secs = f[9].parse().unwrap_or(60);
            }
            Some("required") if f.len() >= 3 => config.required_files.push(RequiredFile {
                relative_path: f[1].clone(),
                min_bytes: f[2].parse().unwrap_or(0),
            }),
            Some("starter") if f.len() >= 4 => config.starter_files.push(StarterFileMeta {
                relative_path: f[1].clone(),
                size: f[2].parse().unwrap_or(0),
                sha256_hex: f[3].clone(),
            }),
            Some("criterion") if f.len() >= 4 => config.criteria.push(PracticalCriterion {
                id: f[1].clone(),
                label: f[2].clone(),
                max_milli: f[3].parse().unwrap_or(0),
            }),
            Some("check") if f.len() >= 10 => config.checks.push(PracticalCheck {
                id: f[1].clone(),
                criterion_id: f[2].clone(),
                label: f[3].clone(),
                kind: f[4].clone(),
                relative_path: f[5].clone(),
                sheet: f[6].clone(),
                cell: f[7].clone(),
                expected: f[8].clone(),
                points_milli: f[9].parse().unwrap_or(0),
            }),
            _ => return Err("Cấu hình thực hành có dòng không nhận diện được.".into()),
        }
    }
    if !seen {
        return Err("Cấu hình thực hành thiếu dòng chính.".into());
    }
    Ok(config)
}

/// JSON an toàn gửi học sinh: chỉ hướng dẫn, ứng dụng được phép, file bắt
/// buộc và điểm; không gửi tiêu chí/kiểm tra tự động chi tiết.
pub fn practical_student_json(config: &PracticalConfig, folder_name: &str) -> String {
    fn js(s: &str) -> String {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '<' => out.push_str("\\u003c"),
                '>' => out.push_str("\\u003e"),
                '&' => out.push_str("\\u0026"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
    let apps: Vec<String> = config
        .allowed_apps
        .iter()
        .map(|code| {
            format!(
                "{{\"code\":{},\"label\":{}}}",
                js(code),
                js(practical_app_label(code).unwrap_or(code))
            )
        })
        .collect();
    let required: Vec<String> = config
        .required_files
        .iter()
        .map(|f| js(&f.relative_path))
        .collect();
    let starters: Vec<String> = config
        .starter_files
        .iter()
        .map(|f| js(&f.relative_path))
        .collect();
    format!(
        "{{\"enabled\":{},\"instructions\":{},\"folder\":{},\"theory_points_milli\":{},\"practical_points_milli\":{},\"allowed_apps\":[{}],\"required_files\":[{}],\"starter_files\":[{}],\"autosave_secs\":{}}}",
        config.enabled,
        js(&config.instructions),
        js(folder_name),
        config.theory_points_milli,
        config.practical_points_milli,
        apps.join(","),
        required.join(","),
        starters.join(","),
        config.autosave_secs
    )
}

fn fold_text(s: &str) -> String {
    s.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(c) = decoded {
            out.push(c);
        } else {
            out.push_str(&tail[..=end]);
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn xml_text(xml: &str) -> String {
    // Không chèn khoảng trắng ở mọi thẻ: chữ bị chia thành nhiều run
    // trong Word/PowerPoint vẫn nối đúng. Chỉ ranh giới đoạn/ô/dòng mới
    // thành khoảng trắng để hai đoạn không dính thành một từ giả.
    let mut marked = xml.to_string();
    for boundary in [
        "</w:p>",
        "</a:p>",
        "</text:p>",
        "</text:h>",
        "</w:tc>",
        "</table:table-cell>",
        "<w:br",
        "<a:br",
        "<w:tab",
        "<text:tab",
    ] {
        marked = marked.replace(boundary, " ");
    }
    // Bỏ nội dung xóa theo dõi thay đổi và chú thích ẩn khỏi text chấm.
    for (open, close) in [
        ("<w:del", "</w:del>"),
        ("<w:comment", "</w:comment>"),
        ("<w:instrText", "</w:instrText>"),
    ] {
        loop {
            let Some(start) = marked.find(open) else {
                break;
            };
            let Some(end_rel) = marked[start..].find(close) else {
                break;
            };
            let end = start + end_rel + close.len();
            marked.replace_range(start..end, " ");
        }
    }
    let mut out = String::new();
    let mut in_tag = false;
    for c in marked.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    xml_unescape(&out)
}

fn normalized_contains(haystack: &str, needle: &str) -> bool {
    let hay = fold_text(haystack);
    let need = fold_text(needle);
    !need.is_empty() && hay.contains(&need)
}

fn formula_contains(formula: &str, expected: &str) -> bool {
    fn normalize(raw: &str) -> String {
        let mut out = raw
            .trim()
            .trim_start_matches('=')
            .to_ascii_uppercase()
            .replace(' ', "")
            .replace("_XLFN.", "")
            .replace('$', "");
        // Bỏ tiền tố sheet đơn giản Sheet1!A1 -> A1, 'Sheet 1'!A1 -> A1.
        while let Some(bang) = out.find('!') {
            let before = &out[..bang];
            let start = before
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '\''))
                .map(|i| i + 1)
                .unwrap_or(0);
            out.replace_range(start..=bang, "");
        }
        out
    }
    let formula = normalize(formula);
    let expected = normalize(expected);
    if formula.is_empty() || expected.is_empty() {
        return false;
    }
    // Nếu expected là tên hàm thuần, khớp đúng tên hàm có dấu '(' sau,
    // nên SUM không khớp SUMIF. Nếu expected có tham số/ô, khớp đoạn
    // công thức nhưng không để A1 khớp A10 ở biên phải là chữ số.
    let mut start = 0usize;
    while let Some(rel) = formula[start..].find(&expected) {
        let at = start + rel;
        let before_ok = at == 0
            || !formula.as_bytes()[at - 1].is_ascii_alphanumeric()
                && formula.as_bytes()[at - 1] != b'_';
        let after_at = at + expected.len();
        let after = formula.as_bytes().get(after_at).copied();
        let expected_is_function = expected
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c == '.');
        let after_ok = if expected_is_function {
            after == Some(b'(')
        } else {
            after.map(|c| !c.is_ascii_digit()).unwrap_or(true)
        };
        if before_ok && after_ok {
            return true;
        }
        start = at + 1;
        if start >= formula.len() {
            break;
        }
    }
    false
}

fn format_contains(format: &str, expected: &str) -> bool {
    let format = fold_text(format).replace(' ', "");
    let expected = fold_text(expected).replace(' ', "");
    if format.is_empty() || expected.is_empty() {
        return false;
    }
    if format == expected {
        return true;
    }
    // Khớp theo đoạn định dạng có biên ; hoặc đầu/cuối, tránh 0.0 khớp
    // trong 10.00 một cách vô nghĩa; vẫn cho phép #,##0.00 chứa 0.00.
    format.split(';').any(|part| {
        part == expected
            || part.ends_with(&expected)
                && part[..part.len() - expected.len()]
                    .chars()
                    .last()
                    .map(|c| !c.is_ascii_digit())
                    .unwrap_or(true)
    })
}

fn scratch_contains(project: &str, expected: &str) -> bool {
    // Chỉ khớp opcode khối lệnh hoặc giá trị chuỗi JSON, không khớp
    // tên biến/chú thích/tên nhân vật chứa chuỗi con.
    let expected_fold = fold_text(expected);
    if expected_fold.is_empty() {
        return false;
    }
    let lower = project.to_ascii_lowercase();
    let expected_lower = expected.trim().to_ascii_lowercase();
    if lower.contains(&format!("\"opcode\":\"{}\"", expected_lower))
        || lower.contains(&format!("\"opcode\": \"{}\"", expected_lower))
    {
        return true;
    }
    if expected_lower.contains('_') {
        // Mã khối lệnh chỉ khớp opcode thật, không khớp tên nhân vật,
        // tên biến hay chú thích trùng chuỗi.
        return false;
    }
    // Giá trị chuỗi nguyên văn trong JSON (say/ask/biến hiển thị...):
    // lấy mọi chuỗi JSON đã giải escape đơn giản rồi so khớp chứa.
    let mut chars = project.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut value = String::new();
        let mut escaped = false;
        for ch in chars.by_ref() {
            if escaped {
                value.push(match ch {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                break;
            } else {
                value.push(ch);
            }
        }
        // Bỏ qua khóa cấu trúc thường gặp; chỉ xét giá trị nội dung.
        if matches!(
            value.as_str(),
            "opcode"
                | "next"
                | "parent"
                | "inputs"
                | "fields"
                | "shadow"
                | "topLevel"
                | "targets"
                | "blocks"
                | "variables"
                | "lists"
                | "name"
                | "id"
        ) {
            continue;
        }
        if fold_text(&value).contains(&expected_fold)
            && (value.contains(' ') || fold_text(&value) == expected_fold)
        {
            return true;
        }
    }
    false
}

fn attr_value(tag: &str, names: &[&str]) -> Option<String> {
    for name in names {
        for quote in ['"', '\''] {
            let needle = format!("{name}={quote}");
            if let Some(at) = tag.find(&needle) {
                let rest = &tag[at + needle.len()..];
                if let Some(end) = rest.find(quote) {
                    return Some(xml_unescape(&rest[..end]));
                }
            }
        }
    }
    None
}

fn count_occurrences(haystack: &str, needle: &str) -> usize {
    haystack.match_indices(needle).count()
}

struct ZipEntries {
    map: HashMap<String, Vec<u8>>,
    names: Vec<String>,
}

fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]))
}
fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *data.get(at)?,
        *data.get(at + 1)?,
        *data.get(at + 2)?,
        *data.get(at + 3)?,
    ]))
}

fn unzip_limited(data: &[u8]) -> Result<ZipEntries, String> {
    if data.len() < 22 {
        return Err("File không phải gói Office/Scratch hợp lệ.".into());
    }
    let search_start = data.len().saturating_sub(65_557);
    let mut eocd = None;
    for at in (search_start..=data.len() - 22).rev() {
        if read_u32(data, at) == Some(0x0605_4b50) {
            eocd = Some(at);
            break;
        }
    }
    let eocd = eocd.ok_or_else(|| "Không tìm thấy mục lục ZIP trong file.".to_string())?;
    let count = read_u16(data, eocd + 10).unwrap_or(0) as usize;
    let central_size = read_u32(data, eocd + 12).unwrap_or(0) as usize;
    let central_offset = read_u32(data, eocd + 16).unwrap_or(0) as usize;
    if count > 4096
        || central_offset
            .checked_add(central_size)
            .map_or(true, |end| end > data.len())
    {
        return Err("Mục lục ZIP vượt giới hạn an toàn.".into());
    }
    let mut map = HashMap::new();
    let mut names = Vec::new();
    let mut total = 0usize;
    let mut at = central_offset;
    for _ in 0..count {
        if read_u32(data, at) != Some(0x0201_4b50) {
            return Err("Mục lục ZIP bị hỏng.".into());
        }
        let method = read_u16(data, at + 10).ok_or("ZIP hỏng")?;
        let compressed_size = read_u32(data, at + 20).ok_or("ZIP hỏng")? as usize;
        let uncompressed_size = read_u32(data, at + 24).ok_or("ZIP hỏng")? as usize;
        let name_len = read_u16(data, at + 28).ok_or("ZIP hỏng")? as usize;
        let extra_len = read_u16(data, at + 30).ok_or("ZIP hỏng")? as usize;
        let comment_len = read_u16(data, at + 32).ok_or("ZIP hỏng")? as usize;
        let local_offset = read_u32(data, at + 42).ok_or("ZIP hỏng")? as usize;
        let name_start = at + 46;
        let name_end = name_start.checked_add(name_len).ok_or("ZIP hỏng")?;
        let name = String::from_utf8_lossy(data.get(name_start..name_end).ok_or("ZIP hỏng")?)
            .replace('\\', "/");
        at = name_end + extra_len + comment_len;
        if name.ends_with('/') || name.contains("../") || name.starts_with('/') {
            continue;
        }
        if uncompressed_size > MAX_ZIP_ENTRY_BYTES {
            return Err(format!(
                "Thành phần '{name}' trong file quá lớn để kiểm tra an toàn."
            ));
        }
        total = total.saturating_add(uncompressed_size);
        if total > MAX_ZIP_TOTAL_BYTES {
            return Err("File giải nén vượt giới hạn an toàn (nghi zip bomb).".into());
        }
        if read_u32(data, local_offset) != Some(0x0403_4b50) {
            return Err("Đầu mục ZIP cục bộ bị hỏng.".into());
        }
        let local_name_len = read_u16(data, local_offset + 26).ok_or("ZIP hỏng")? as usize;
        let local_extra_len = read_u16(data, local_offset + 28).ok_or("ZIP hỏng")? as usize;
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data_end = data_start.checked_add(compressed_size).ok_or("ZIP hỏng")?;
        let compressed = data.get(data_start..data_end).ok_or("ZIP bị cắt cụt")?;
        let content = match method {
            0 => compressed.to_vec(),
            8 => inflate_raw(compressed, uncompressed_size)?,
            _ => {
                return Err(format!(
                    "File dùng cách nén ZIP chưa hỗ trợ (method {method})."
                ))
            }
        };
        if content.len() != uncompressed_size {
            return Err(format!(
                "Thành phần '{name}' giải nén không khớp dung lượng khai báo."
            ));
        }
        let key = name.to_ascii_lowercase();
        if map.contains_key(&key) {
            return Err(format!(
                "File có thành phần trùng '{name}' nên không chấm tự động chắc chắn."
            ));
        }
        names.push(name.clone());
        map.insert(key, content);
    }
    Ok(ZipEntries { map, names })
}

impl ZipEntries {
    fn text(&self, name: &str) -> Option<String> {
        self.map
            .get(&name.to_ascii_lowercase())
            .map(|data| String::from_utf8_lossy(data).into_owned())
    }
    fn has_prefix(&self, prefix: &str) -> usize {
        self.names
            .iter()
            .filter(|n| n.to_ascii_lowercase().starts_with(prefix))
            .count()
    }
}

fn document_text(zip: &ZipEntries) -> Option<String> {
    if let Some(xml) = zip.text("word/document.xml") {
        return Some(xml_text(&xml));
    }
    if let Some(xml) = zip.text("content.xml") {
        return Some(xml_text(&xml));
    }
    None
}

fn heading_texts(zip: &ZipEntries) -> Vec<String> {
    let Some(xml) = zip.text("word/document.xml") else {
        if let Some(content) = zip.text("content.xml") {
            let mut out = Vec::new();
            let mut rest = content.as_str();
            while let Some(at) = rest.find("<text:h") {
                let tail = &rest[at..];
                let Some(end) = tail.find("</text:h>") else {
                    break;
                };
                out.push(xml_text(&tail[..end]));
                rest = &tail[end + 9..];
            }
            return out;
        }
        return Vec::new();
    };
    // Ánh xạ styleId -> tên style/outline từ styles.xml nếu có.
    let mut heading_style_ids: std::collections::HashSet<String> = Default::default();
    if let Some(styles) = zip.text("word/styles.xml") {
        let mut rest = styles.as_str();
        while let Some(at) = rest.find("<w:style") {
            let tail = &rest[at..];
            let Some(end) = tail.find("</w:style>") else {
                break;
            };
            let block = &tail[..end];
            let tag_end = block.find('>').unwrap_or(block.len());
            if let Some(style_id) = attr_value(&block[..tag_end], &["w:styleId", "styleId"]) {
                let lower = block.to_ascii_lowercase();
                let name_is_heading = lower.contains("w:name w:val=\"heading")
                    || lower.contains("w:name w:val=\"title\"")
                    || lower.contains("w:name w:val=\"tieu de")
                    || lower.contains("w:name w:val=\"tiêu đề");
                let outline = lower.contains("<w:outlinelevel");
                if name_is_heading || outline {
                    heading_style_ids.insert(style_id.to_ascii_lowercase());
                }
            }
            rest = &tail[end + 10..];
        }
    }
    let mut out = Vec::new();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<w:p") {
        let tail = &rest[at..];
        // Chỉ đoạn văn thật <w:p> hoặc <w:p ...>, không phải <w:pPr>.
        let next = tail.as_bytes().get(4).copied();
        if !matches!(next, Some(b'>') | Some(b' ') | Some(b'\t')) {
            rest = &tail[4..];
            continue;
        }
        let Some(end) = tail.find("</w:p>") else {
            break;
        };
        let paragraph = &tail[..end];
        let lower = paragraph.to_ascii_lowercase();
        let mut is_heading = false;
        if let Some(style_at) = lower.find("<w:pstyle") {
            let style_tail = &paragraph[style_at..];
            let tag_end = style_tail.find('>').unwrap_or(style_tail.len());
            if let Some(style_id) = attr_value(&style_tail[..tag_end], &["w:val", "val"]) {
                let id = style_id.trim().to_ascii_lowercase().replace(' ', "");
                is_heading = heading_style_ids.contains(&style_id.to_ascii_lowercase())
                    || id == "title"
                    || id.starts_with("heading") && id[7..].chars().all(|c| c.is_ascii_digit())
                    || id.starts_with("tieude")
                    || id.starts_with("tiêuđề");
            }
        }
        if lower.contains("<w:outlinelevel") {
            is_heading = true;
        }
        if is_heading {
            let text = xml_text(paragraph);
            if !text.trim().is_empty() {
                out.push(text);
            }
        }
        rest = &tail[end + 6..];
    }
    out
}

#[derive(Default, Clone)]
struct ExcelCell {
    value: String,
    formula: String,
    format: String,
}

fn excel_sheets(zip: &ZipEntries) -> Result<Vec<(String, String)>, String> {
    // ODF Calc: table:table table:name
    if let Some(content) = zip.text("content.xml") {
        let mut sheets = Vec::new();
        let mut rest = content.as_str();
        while let Some(at) = rest.find("<table:table") {
            let tail = &rest[at..];
            let Some(tag_end) = tail.find('>') else { break };
            if let Some(name) = attr_value(&tail[..tag_end], &["table:name", "name"]) {
                sheets.push((name, String::new()));
            }
            rest = &tail[tag_end + 1..];
        }
        if !sheets.is_empty() {
            return Ok(sheets);
        }
    }
    let workbook = zip
        .text("xl/workbook.xml")
        .ok_or_else(|| "File Excel thiếu xl/workbook.xml.".to_string())?;
    let rels = zip.text("xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut rel_targets: HashMap<String, String> = HashMap::new();
    let mut rest = rels.as_str();
    while let Some(at) = rest.find("<Relationship") {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..end];
        if let (Some(id), Some(target)) = (attr_value(tag, &["Id"]), attr_value(tag, &["Target"])) {
            let normalized = if target.starts_with('/') {
                target.trim_start_matches('/').to_string()
            } else if target.starts_with("xl/") {
                target
            } else {
                format!("xl/{target}")
            };
            rel_targets.insert(id, normalized.replace('\\', "/"));
        }
        rest = &tail[end + 1..];
    }
    let mut sheets = Vec::new();
    let mut rest = workbook.as_str();
    while let Some(at) = rest.find("<sheet") {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..end];
        if let Some(name) = attr_value(tag, &["name"]) {
            let rid = attr_value(tag, &["r:id", "id"]).unwrap_or_default();
            let target = rel_targets
                .get(&rid)
                .cloned()
                .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", sheets.len() + 1));
            sheets.push((name, target));
        }
        rest = &tail[end + 1..];
    }
    if sheets.is_empty() {
        return Err("File Excel không có trang tính đọc được.".into());
    }
    Ok(sheets)
}

fn shared_strings(zip: &ZipEntries) -> Vec<String> {
    let Some(xml) = zip.text("xl/sharedStrings.xml") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<si") {
        let tail = &rest[at..];
        let Some(end) = tail.find("</si>") else { break };
        out.push(
            xml_text(&tail[..end])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
        rest = &tail[end + 5..];
    }
    out
}

fn excel_formats(zip: &ZipEntries) -> Vec<String> {
    let Some(xml) = zip.text("xl/styles.xml") else {
        return Vec::new();
    };
    let mut custom: HashMap<String, String> = HashMap::new();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<numFmt") {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..end];
        if let (Some(id), Some(code)) = (
            attr_value(tag, &["numFmtId"]),
            attr_value(tag, &["formatCode"]),
        ) {
            custom.insert(id, code);
        }
        rest = &tail[end + 1..];
    }
    let builtins: HashMap<&str, &str> = [
        ("1", "0"),
        ("2", "0.00"),
        ("3", "#,##0"),
        ("4", "#,##0.00"),
        ("9", "0%"),
        ("10", "0.00%"),
        ("11", "0.00E+00"),
        ("12", "# ?/?"),
        ("14", "mm-dd-yy"),
        ("15", "d-mmm-yy"),
        ("16", "d-mmm"),
        ("17", "mmm-yy"),
        ("18", "h:mm AM/PM"),
        ("19", "h:mm:ss AM/PM"),
        ("20", "h:mm"),
        ("21", "h:mm:ss"),
        ("22", "m/d/yy h:mm"),
        ("37", "#,##0 ;(#,##0)"),
        ("38", "#,##0 ;[Red](#,##0)"),
        ("39", "#,##0.00;(#,##0.00)"),
        ("40", "#,##0.00;[Red](#,##0.00)"),
        (
            "44",
            "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)",
        ),
        ("45", "mm:ss"),
        ("46", "[h]:mm:ss"),
        ("47", "mmss.0"),
        ("48", "##0.0E+0"),
        ("49", "@"),
    ]
    .into_iter()
    .collect();
    let Some(xfs_at) = xml.find("<cellXfs") else {
        return Vec::new();
    };
    let xfs = &xml[xfs_at..];
    let xfs_end = xfs.find("</cellXfs>").unwrap_or(xfs.len());
    let mut formats = Vec::new();
    let mut rest = &xfs[..xfs_end];
    while let Some(at) = rest.find("<xf") {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..end];
        let id = attr_value(tag, &["numFmtId"]).unwrap_or_else(|| "0".into());
        formats.push(
            custom
                .get(&id)
                .cloned()
                .or_else(|| builtins.get(id.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| format!("numFmtId={id}")),
        );
        rest = &tail[end + 1..];
    }
    formats
}

fn excel_cell(zip: &ZipEntries, sheet_name: &str, cell_ref: &str) -> Result<ExcelCell, String> {
    // ODF Calc cell cơ bản: duyệt hàng/cột của đúng bảng; đủ cho kiểm tra
    // giá trị chắc chắn, công thức ODF nằm ở table:formula.
    if zip.text("xl/workbook.xml").is_none() {
        if let Some(content) = zip.text("content.xml") {
            return odf_cell(&content, sheet_name, cell_ref);
        }
    }
    let sheets = excel_sheets(zip)?;
    let (_, target) = sheets
        .iter()
        .find(|(name, _)| fold_text(name) == fold_text(sheet_name))
        .ok_or_else(|| format!("Không có trang tính '{sheet_name}'."))?;
    let xml = zip
        .text(target)
        .ok_or_else(|| format!("Không đọc được trang tính '{sheet_name}'."))?;
    let shared = shared_strings(zip);
    let formats = excel_formats(zip);
    let wanted = cell_ref.trim().to_ascii_uppercase();
    let mut rest = xml.as_str();
    while let Some(at) = rest.find("<c ") {
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let tag = &tail[..tag_end];
        if attr_value(tag, &["r"]).map(|r| r.to_ascii_uppercase()) != Some(wanted.clone()) {
            rest = &tail[tag_end + 1..];
            continue;
        }
        if tag.ends_with('/') {
            return Ok(ExcelCell::default());
        }
        let Some(end) = tail.find("</c>") else { break };
        let body = &tail[tag_end + 1..end];
        let formula = extract_element_text(body, "f");
        let raw_value = extract_element_text(body, "v");
        let inline = extract_element_text(body, "is");
        let cell_type = attr_value(tag, &["t"]).unwrap_or_default();
        let value = if cell_type == "s" {
            raw_value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|idx| shared.get(idx).cloned())
                .unwrap_or_default()
        } else if cell_type == "inlineStr" || !inline.is_empty() {
            inline.split_whitespace().collect::<Vec<_>>().join(" ")
        } else if cell_type == "b" {
            if raw_value.trim() == "1" {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        } else {
            raw_value.trim().to_string()
        };
        let format = attr_value(tag, &["s"])
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|idx| formats.get(idx).cloned())
            .unwrap_or_else(|| "General".into());
        return Ok(ExcelCell {
            value,
            formula,
            format,
        });
    }
    Ok(ExcelCell::default())
}

fn extract_element_text(xml: &str, element: &str) -> String {
    let open = format!("<{element}");
    let Some(at) = xml.find(&open) else {
        return String::new();
    };
    let tail = &xml[at..];
    let Some(tag_end) = tail.find('>') else {
        return String::new();
    };
    if tail[..tag_end].ends_with('/') {
        return String::new();
    }
    let close = format!("</{element}>");
    let Some(end) = tail.find(&close) else {
        return String::new();
    };
    xml_text(&tail[tag_end + 1..end])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn odf_cell(content: &str, sheet_name: &str, cell_ref: &str) -> Result<ExcelCell, String> {
    let (col, row) =
        parse_cell_ref(cell_ref).ok_or_else(|| format!("Ô '{cell_ref}' không hợp lệ."))?;
    let mut rest = content;
    let mut table_xml = None;
    while let Some(at) = rest.find("<table:table") {
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let name = attr_value(&tail[..tag_end], &["table:name", "name"]).unwrap_or_default();
        let end = tail.find("</table:table>").unwrap_or(tail.len());
        if fold_text(&name) == fold_text(sheet_name) {
            table_xml = Some(&tail[..end]);
            break;
        }
        rest = &tail[end..];
    }
    let table = table_xml.ok_or_else(|| format!("Không có trang tính '{sheet_name}'."))?;
    let mut current_row = 0usize;
    let mut rest = table;
    while let Some(at) = rest.find("<table:table-row") {
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let repeat = attr_value(&tail[..tag_end], &["table:number-rows-repeated"])
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .min(100_000);
        let end = tail.find("</table:table-row>").unwrap_or(tail.len());
        if row >= current_row && row < current_row + repeat {
            let row_xml = &tail[..end];
            let mut current_col = 0usize;
            let mut cells = row_xml;
            while let Some(cat) = cells.find("<table:table-cell") {
                let ctail = &cells[cat..];
                let Some(ctag_end) = ctail.find('>') else {
                    break;
                };
                let ctag = &ctail[..ctag_end];
                let crepeat = attr_value(ctag, &["table:number-columns-repeated"])
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .min(16_384);
                let cend = ctail.find("</table:table-cell>").unwrap_or(ctail.len());
                if col >= current_col && col < current_col + crepeat {
                    let value = attr_value(ctag, &["office:value", "office:string-value"])
                        .unwrap_or_else(|| {
                            xml_text(&ctail[..cend])
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                        });
                    return Ok(ExcelCell {
                        value,
                        formula: attr_value(ctag, &["table:formula"]).unwrap_or_default(),
                        format: attr_value(ctag, &["table:style-name"]).unwrap_or_default(),
                    });
                }
                current_col += crepeat;
                cells = &ctail[cend..];
            }
            return Ok(ExcelCell::default());
        }
        current_row += repeat;
        rest = &tail[end..];
    }
    Ok(ExcelCell::default())
}

fn parse_cell_ref(cell_ref: &str) -> Option<(usize, usize)> {
    let raw = cell_ref.trim().replace('$', "").to_ascii_uppercase();
    let split = raw.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = raw.split_at(split);
    if letters.is_empty() || digits.is_empty() {
        return None;
    }
    let mut col = 0usize;
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        col = col * 26 + (c as usize - 'A' as usize + 1);
    }
    let row: usize = digits.parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((col - 1, row - 1))
}

fn parse_number(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(' ', "").replace(',', ".");
    cleaned.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn values_equal(actual: &str, expected: &str) -> bool {
    if let (Some(a), Some(e)) = (parse_number(actual), parse_number(expected)) {
        return (a - e).abs() <= 0.000_001_f64.max(e.abs() * 0.000_001);
    }
    fold_text(actual) == fold_text(expected)
}

fn find_file<'a>(
    files: &'a [PracticalFileData],
    relative_path: &str,
) -> Option<&'a PracticalFileData> {
    let wanted = relative_path.replace('\\', "/").to_ascii_lowercase();
    files
        .iter()
        .find(|f| f.relative_path.replace('\\', "/").to_ascii_lowercase() == wanted)
}

pub fn evaluate_practical(
    config: &PracticalConfig,
    files: &[PracticalFileData],
) -> PracticalEvaluation {
    let mut evaluation = PracticalEvaluation::default();
    for required in &config.required_files {
        match find_file(files, &required.relative_path) {
            Some(file) if file.data.len() as u64 >= required.min_bytes.max(1) => {
                evaluation
                    .present_files
                    .push(required.relative_path.clone());
            }
            Some(_) => evaluation
                .missing_files
                .push(format!("{} (file trống/quá nhỏ)", required.relative_path)),
            None => evaluation
                .missing_files
                .push(required.relative_path.clone()),
        }
    }
    evaluation.complete = evaluation.missing_files.is_empty();
    let mut zip_cache: HashMap<String, Result<ZipEntries, String>> = HashMap::new();
    let mut by_criterion: HashMap<String, i64> = HashMap::new();
    for check in &config.checks {
        let (passed, detail) = evaluate_check(check, files, &mut zip_cache);
        let points = if passed { check.points_milli } else { 0 };
        *by_criterion.entry(check.criterion_id.clone()).or_default() += points;
        evaluation.results.push(PracticalCheckResult {
            check_id: check.id.clone(),
            criterion_id: check.criterion_id.clone(),
            label: check.label.clone(),
            passed,
            detail,
            points_milli: points,
            max_milli: check.points_milli,
        });
    }
    for criterion in &config.criteria {
        let auto = by_criterion
            .get(&criterion.id)
            .copied()
            .unwrap_or(0)
            .min(criterion.max_milli);
        evaluation.auto_milli += auto;
        evaluation
            .auto_by_criterion
            .push((criterion.id.clone(), auto));
    }
    evaluation
}

fn evaluate_check(
    check: &PracticalCheck,
    files: &[PracticalFileData],
    zip_cache: &mut HashMap<String, Result<ZipEntries, String>>,
) -> (bool, String) {
    let Some(file) = find_file(files, &check.relative_path) else {
        return (false, format!("Chưa có file '{}'.", check.relative_path));
    };
    if check.kind == "file_exists" {
        return (
            !file.data.is_empty(),
            format!(
                "Đã có file '{}' ({} bytes).",
                check.relative_path,
                file.data.len()
            ),
        );
    }
    if check.kind == "file_min_bytes" {
        let min = check.expected.trim().parse::<u64>().unwrap_or(1);
        return (
            file.data.len() as u64 >= min,
            format!(
                "File có {} bytes, yêu cầu ít nhất {min} bytes.",
                file.data.len()
            ),
        );
    }
    if check.kind == "text_contains" {
        let text = String::from_utf8_lossy(&file.data);
        let passed = normalized_contains(&text, &check.expected);
        return (
            passed,
            if passed {
                format!("File chứa '{}'.", check.expected)
            } else {
                format!("File chưa chứa '{}'.", check.expected)
            },
        );
    }
    let key = file.relative_path.to_ascii_lowercase();
    let zip = zip_cache
        .entry(key)
        .or_insert_with(|| unzip_limited(&file.data));
    let zip = match zip {
        Ok(zip) => zip,
        Err(e) => return (false, format!("Không đọc chắc chắn được file: {e}")),
    };
    match check.kind.as_str() {
        "sheet_exists" => match excel_sheets(zip) {
            Ok(sheets) => {
                let passed = sheets
                    .iter()
                    .any(|(name, _)| fold_text(name) == fold_text(&check.sheet));
                (
                    passed,
                    format!(
                        "Trang tính hiện có: {}.",
                        sheets
                            .iter()
                            .map(|(n, _)| n.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                )
            }
            Err(e) => (false, e),
        },
        "cell_value" => match excel_cell(zip, &check.sheet, &check.cell) {
            Ok(cell) => (
                values_equal(&cell.value, &check.expected),
                format!(
                    "Ô {}!{} = '{}', yêu cầu '{}'.",
                    check.sheet, check.cell, cell.value, check.expected
                ),
            ),
            Err(e) => (false, e),
        },
        "cell_formula_contains" => match excel_cell(zip, &check.sheet, &check.cell) {
            Ok(cell) => {
                let formula = cell.formula.trim().trim_start_matches('=');
                let expected = check.expected.trim().trim_start_matches('=');
                (
                    formula_contains(formula, expected),
                    format!(
                        "Công thức ô {}!{}: '{}', yêu cầu chứa '{}'.",
                        check.sheet, check.cell, cell.formula, check.expected
                    ),
                )
            }
            Err(e) => (false, e),
        },
        "cell_format_contains" => match excel_cell(zip, &check.sheet, &check.cell) {
            Ok(cell) => (
                format_contains(&cell.format, &check.expected),
                format!(
                    "Định dạng ô {}!{}: '{}', yêu cầu chứa '{}'.",
                    check.sheet, check.cell, cell.format, check.expected
                ),
            ),
            Err(e) => (false, e),
        },
        "doc_contains" => {
            let text = document_text(zip).unwrap_or_default();
            let passed = normalized_contains(&text, &check.expected);
            (
                passed,
                if passed {
                    format!("Văn bản chứa '{}'.", check.expected)
                } else {
                    format!("Văn bản chưa chứa '{}'.", check.expected)
                },
            )
        }
        "doc_heading_contains" => {
            let headings = heading_texts(zip);
            let passed = headings
                .iter()
                .any(|h| fold_text(h).contains(&fold_text(&check.expected)));
            (
                passed,
                format!("Tiêu đề đọc được: {}.", headings.join(" | ")),
            )
        }
        "doc_table_count" | "doc_image_count" | "doc_list_count" => {
            let xml = zip
                .text("word/document.xml")
                .or_else(|| zip.text("content.xml"))
                .unwrap_or_default();
            let count = match check.kind.as_str() {
                "doc_table_count" => {
                    // Chỉ bảng cấp ngoài cùng; bảng lồng trong ô không
                    // làm tăng số bảng yêu cầu.
                    let mut depth = 0usize;
                    let mut top = 0usize;
                    let mut rest = xml.as_str();
                    loop {
                        let open = rest.find("<w:tbl");
                        let close = rest.find("</w:tbl>");
                        match (open, close) {
                            (Some(o), Some(c)) if o < c => {
                                if depth == 0 {
                                    top += 1;
                                }
                                depth += 1;
                                rest = &rest[o + 6..];
                            }
                            (Some(_), Some(c)) | (None, Some(c)) => {
                                depth = depth.saturating_sub(1);
                                rest = &rest[c + 8..];
                            }
                            (Some(o), None) => {
                                if depth == 0 {
                                    top += 1;
                                }
                                depth += 1;
                                rest = &rest[o + 6..];
                            }
                            (None, None) => break,
                        }
                    }
                    top + count_occurrences(&xml, "<table:table ")
                        + count_occurrences(&xml, "<table:table>")
                }
                "doc_image_count" => {
                    // Đếm ảnh nhúng một lần: ưu tiên media thật, nếu
                    // không có media mới đếm blip trong document.
                    let media = zip.has_prefix("word/media/") + zip.has_prefix("pictures/");
                    if media > 0 {
                        media
                    } else {
                        count_occurrences(&xml, "<a:blip")
                    }
                }
                _ => {
                    // Số danh sách riêng theo numId; nếu không đọc được
                    // numId mới đếm đoạn có numPr.
                    let mut ids: std::collections::HashSet<String> = Default::default();
                    let mut rest = xml.as_str();
                    while let Some(at) = rest.find("<w:numId") {
                        let tail = &rest[at..];
                        let tag_end = tail.find('>').unwrap_or(tail.len());
                        if let Some(id) = attr_value(&tail[..tag_end], &["w:val", "val"]) {
                            ids.insert(id);
                        }
                        rest = &tail[tag_end + 1..];
                    }
                    if !ids.is_empty() {
                        ids.len()
                    } else {
                        count_occurrences(&xml, "<w:numPr") + count_occurrences(&xml, "<text:list")
                    }
                }
            };
            let min = check.expected.trim().parse::<usize>().unwrap_or(1);
            (
                count >= min,
                format!("Đếm được {count}, yêu cầu ít nhất {min}."),
            )
        }
        "ppt_slide_count" => {
            let count = zip
                .names
                .iter()
                .filter(|n| {
                    let low = n.to_ascii_lowercase();
                    low.starts_with("ppt/slides/slide") && low.ends_with(".xml")
                })
                .count();
            let min = check.expected.trim().parse::<usize>().unwrap_or(1);
            (
                count >= min,
                format!("Bài trình chiếu có {count} trang, yêu cầu ít nhất {min}."),
            )
        }
        "ppt_contains" => {
            let mut text = String::new();
            for name in &zip.names {
                let low = name.to_ascii_lowercase();
                if low.starts_with("ppt/slides/slide") && low.ends_with(".xml") {
                    if let Some(xml) = zip.text(name) {
                        text.push_str(&xml_text(&xml));
                        text.push(' ');
                    }
                }
            }
            let passed = normalized_contains(&text, &check.expected);
            (
                passed,
                if passed {
                    format!("Bài trình chiếu chứa '{}'.", check.expected)
                } else {
                    format!("Bài trình chiếu chưa chứa '{}'.", check.expected)
                },
            )
        }
        "scratch_contains" => {
            let project = zip.text("project.json").unwrap_or_default();
            let passed = scratch_contains(&project, &check.expected);
            (
                passed,
                if passed {
                    format!("Dự án Scratch chứa '{}'.", check.expected)
                } else {
                    format!("Dự án Scratch chưa chứa '{}'.", check.expected)
                },
            )
        }
        _ => (false, format!("Loại kiểm tra chưa hỗ trợ: {}", check.kind)),
    }
}

// ---------------------------------------------------------------------------
// DEFLATE (RFC 1951) inflate giới hạn dung lượng đầu ra.
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}
impl<'a> BitReader<'a> {
    fn bits(&mut self, count: u32) -> Result<u32, String> {
        let mut value = 0u32;
        for i in 0..count {
            let byte = *self
                .data
                .get(self.pos)
                .ok_or_else(|| "Dữ liệu nén bị cắt cụt.".to_string())?;
            if (byte >> self.bit) & 1 == 1 {
                value |= 1 << i;
            }
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(value)
    }
    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

#[derive(Clone, Default)]
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}
impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err("Mã Huffman trong file nén không hợp lệ.".into());
            }
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let total: usize = counts[1..].iter().map(|c| *c as usize).sum();
        let mut symbols = vec![0u16; total];
        for (symbol, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbols[offsets[len as usize] as usize] = symbol as u16;
                offsets[len as usize] += 1;
            }
        }
        // Kiểm tra mã không vượt không gian Huffman.
        let mut left = 1i32;
        for len in 1..16 {
            left <<= 1;
            left -= counts[len] as i32;
            if left < 0 {
                return Err("Mã Huffman trong file nén bị thừa.".into());
            }
        }
        Ok(Self { counts, symbols })
    }
    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..16 {
            code |= reader.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                return self
                    .symbols
                    .get((index + (code - first)) as usize)
                    .copied()
                    .ok_or_else(|| "Mã Huffman ngoài phạm vi.".to_string());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("Mã Huffman không hợp lệ.".into())
    }
}

fn inflate_raw(data: &[u8], expected_size: usize) -> Result<Vec<u8>, String> {
    if expected_size > MAX_ZIP_ENTRY_BYTES {
        return Err("Thành phần file quá lớn để giải nén an toàn.".into());
    }
    let mut reader = BitReader {
        data,
        pos: 0,
        bit: 0,
    };
    let mut out = Vec::with_capacity(expected_size.min(1024 * 1024));
    loop {
        let final_block = reader.bits(1)? == 1;
        let block_type = reader.bits(2)?;
        match block_type {
            0 => {
                reader.align_byte();
                let len = read_u16(data, reader.pos).ok_or("Khối nén stored bị cắt cụt")? as usize;
                let nlen = read_u16(data, reader.pos + 2).ok_or("Khối nén stored bị cắt cụt")?;
                if len as u16 != !nlen {
                    return Err("Khối nén stored sai kiểm chứng độ dài.".into());
                }
                reader.pos += 4;
                let end = reader
                    .pos
                    .checked_add(len)
                    .ok_or("Khối nén stored quá dài")?;
                let chunk = data
                    .get(reader.pos..end)
                    .ok_or("Khối nén stored bị cắt cụt")?;
                if out.len() + chunk.len() > expected_size {
                    return Err("Dữ liệu giải nén vượt dung lượng khai báo.".into());
                }
                out.extend_from_slice(chunk);
                reader.pos = end;
            }
            1 | 2 => {
                let (literal_lengths, distance_lengths) = if block_type == 1 {
                    let mut lit = [8u8; 288];
                    lit[144..256].fill(9);
                    lit[256..280].fill(7);
                    (lit.to_vec(), vec![5u8; 32])
                } else {
                    let hlit = reader.bits(5)? as usize + 257;
                    let hdist = reader.bits(5)? as usize + 1;
                    let hclen = reader.bits(4)? as usize + 4;
                    if hlit > 288 || hdist > 32 {
                        return Err("Bảng Huffman động vượt giới hạn.".into());
                    }
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut code_lengths = [0u8; 19];
                    for &idx in ORDER.iter().take(hclen) {
                        code_lengths[idx] = reader.bits(3)? as u8;
                    }
                    let code_huffman = Huffman::new(&code_lengths)?;
                    let total = hlit + hdist;
                    let mut lengths = vec![0u8; total];
                    let mut i = 0usize;
                    while i < total {
                        let symbol = code_huffman.decode(&mut reader)?;
                        match symbol {
                            0..=15 => {
                                lengths[i] = symbol as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(
                                        "Mã lặp độ dài Huffman không có giá trị trước.".into()
                                    );
                                }
                                let previous = lengths[i - 1];
                                let repeat = 3 + reader.bits(2)? as usize;
                                if i + repeat > total {
                                    return Err("Mã lặp độ dài Huffman vượt bảng.".into());
                                }
                                for _ in 0..repeat {
                                    lengths[i] = previous;
                                    i += 1;
                                }
                            }
                            17 => {
                                let repeat = 3 + reader.bits(3)? as usize;
                                if i + repeat > total {
                                    return Err("Mã lặp 0 Huffman vượt bảng.".into());
                                }
                                i += repeat;
                            }
                            18 => {
                                let repeat = 11 + reader.bits(7)? as usize;
                                if i + repeat > total {
                                    return Err("Mã lặp 0 Huffman vượt bảng.".into());
                                }
                                i += repeat;
                            }
                            _ => return Err("Ký hiệu độ dài Huffman không hợp lệ.".into()),
                        }
                    }
                    if lengths.get(256).copied().unwrap_or(0) == 0 {
                        return Err("Bảng Huffman thiếu mã kết thúc khối.".into());
                    }
                    (lengths[..hlit].to_vec(), lengths[hlit..].to_vec())
                };
                let literal_huffman = Huffman::new(&literal_lengths)?;
                let distance_huffman = Huffman::new(&distance_lengths)?;
                const LENGTH_BASE: [usize; 29] = [
                    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67,
                    83, 99, 115, 131, 163, 195, 227, 258,
                ];
                const LENGTH_EXTRA: [u32; 29] = [
                    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5,
                    5, 5, 0,
                ];
                const DIST_BASE: [usize; 30] = [
                    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769,
                    1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
                ];
                const DIST_EXTRA: [u32; 30] = [
                    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11,
                    11, 12, 12, 13, 13,
                ];
                loop {
                    let symbol = literal_huffman.decode(&mut reader)?;
                    match symbol {
                        0..=255 => {
                            if out.len() >= expected_size {
                                return Err("Dữ liệu giải nén vượt dung lượng khai báo.".into());
                            }
                            out.push(symbol as u8);
                        }
                        256 => break,
                        257..=285 => {
                            let idx = (symbol - 257) as usize;
                            let length =
                                LENGTH_BASE[idx] + reader.bits(LENGTH_EXTRA[idx])? as usize;
                            let dist_symbol = distance_huffman.decode(&mut reader)? as usize;
                            if dist_symbol >= 30 {
                                return Err("Khoảng cách DEFLATE không hợp lệ.".into());
                            }
                            let distance = DIST_BASE[dist_symbol]
                                + reader.bits(DIST_EXTRA[dist_symbol])? as usize;
                            if distance == 0 || distance > out.len() {
                                return Err(
                                    "Khoảng cách DEFLATE trỏ ra ngoài dữ liệu đã giải nén.".into(),
                                );
                            }
                            if out.len() + length > expected_size {
                                return Err("Dữ liệu giải nén vượt dung lượng khai báo.".into());
                            }
                            for _ in 0..length {
                                let byte = out[out.len() - distance];
                                out.push(byte);
                            }
                        }
                        _ => return Err("Ký hiệu DEFLATE không hợp lệ.".into()),
                    }
                }
            }
            _ => return Err("Loại khối DEFLATE không hợp lệ.".into()),
        }
        if final_block {
            break;
        }
    }
    if out.len() != expected_size {
        return Err(format!(
            "Dữ liệu giải nén {} bytes, khai báo {expected_size} bytes.",
            out.len()
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xffff_ffffu32;
            for &b in data {
                crc ^= b as u32;
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
                }
            }
            !crc
        }
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            let crc = crc32(data);
            out.extend_from_slice(&0x04034b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0800u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(&0x02014b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x0800u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let central_offset = out.len() as u32;
        let central_len = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x06054b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&central_len.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn config() -> PracticalConfig {
        PracticalConfig {
            enabled: true,
            instructions: "Làm Word và Excel".into(),
            theory_points_milli: 4000,
            practical_points_milli: 6000,
            allowed_apps: vec!["word".into(), "excel".into()],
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
                    max_milli: 3000,
                },
                PracticalCriterion {
                    id: "c2".into(),
                    label: "Excel".into(),
                    max_milli: 3000,
                },
            ],
            checks: vec![
                PracticalCheck {
                    id: "k1".into(),
                    criterion_id: "c1".into(),
                    label: "Có tiêu đề".into(),
                    kind: "doc_heading_contains".into(),
                    relative_path: "BaiLam.docx".into(),
                    expected: "An toàn mạng".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k2".into(),
                    criterion_id: "c1".into(),
                    label: "Có bảng".into(),
                    kind: "doc_table_count".into(),
                    relative_path: "BaiLam.docx".into(),
                    expected: "1".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k3".into(),
                    criterion_id: "c2".into(),
                    label: "Trang Diem".into(),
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
                    cell: "C2".into(),
                    expected: "AVERAGE".into(),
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
                    cell: "C2".into(),
                    expected: "8,5".into(),
                    points_milli: 1000,
                    ..Default::default()
                },
                PracticalCheck {
                    id: "k6".into(),
                    criterion_id: "c2".into(),
                    label: "Định dạng".into(),
                    kind: "cell_format_contains".into(),
                    relative_path: "BangDiem.xlsx".into(),
                    sheet: "Diem".into(),
                    cell: "C2".into(),
                    expected: "0.00".into(),
                    points_milli: 500,
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn config_roundtrip_and_validation() {
        let cfg = config();
        assert!(validate_practical_config(&cfg).is_empty());
        assert_eq!(
            deserialize_practical_config(&serialize_practical_config(&cfg)).unwrap(),
            cfg
        );
        let student_text = serialize_practical_student_config(&cfg);
        assert!(!student_text.contains("check\t"));
        assert!(!student_text.contains("criterion\t"));
        assert!(!student_text.contains("8,5"));
        assert!(normalize_relative_path("../Bai.docx").is_err());
        assert!(normalize_relative_path("Nhom1/Bai.docx").is_ok());
    }

    #[test]
    fn evaluates_word_and_excel_certain_checks() {
        let docx = zip_stored(&[(
            "word/document.xml",
            br#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>An toan mang</w:t></w:r></w:p><w:tbl></w:tbl><w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>Muc mot</w:t></w:r></w:p></w:body></w:document>"#,
        )]);
        // Dùng đúng dấu tiếng Việt trong file thật.
        let docx = {
            let xml = "<w:document><w:body><w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>An toàn mạng</w:t></w:r></w:p><w:tbl></w:tbl></w:body></w:document>";
            let _ = docx;
            zip_stored(&[("word/document.xml", xml.as_bytes())])
        };
        let xlsx = zip_stored(&[
            (
                "xl/workbook.xml",
                br#"<workbook xmlns:r="x"><sheets><sheet name="Diem" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<worksheet><sheetData><row r="2"><c r="A2"><v>8</v></c><c r="B2"><v>9</v></c><c r="C2" s="1"><f>AVERAGE(A2:B2)</f><v>8.5</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/styles.xml",
                br#"<styleSheet><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="2" applyNumberFormat="1"/></cellXfs></styleSheet>"#,
            ),
        ]);
        let evaluation = evaluate_practical(
            &config(),
            &[
                PracticalFileData {
                    relative_path: "BaiLam.docx".into(),
                    data: docx,
                },
                PracticalFileData {
                    relative_path: "BangDiem.xlsx".into(),
                    data: xlsx,
                },
            ],
        );
        assert!(evaluation.complete, "{evaluation:?}");
        assert_eq!(evaluation.auto_milli, 5000);
        assert!(
            evaluation.results.iter().all(|r| r.passed),
            "{evaluation:?}"
        );
    }

    #[test]
    fn missing_and_wrong_files_do_not_pass() {
        let evaluation = evaluate_practical(&config(), &[]);
        assert!(!evaluation.complete);
        assert_eq!(evaluation.missing_files.len(), 2);
        assert_eq!(evaluation.auto_milli, 0);
    }

    #[test]
    fn grading_avoids_common_false_positives() {
        assert!(!formula_contains("SUMIF(A1:A9,\">5\")", "SUM"));
        assert!(formula_contains("SUM(A1:A9)", "SUM"));
        assert!(formula_contains("_xlfn.XLOOKUP(A1,B:B,C:C)", "XLOOKUP"));
        assert!(!formula_contains("A10+B1", "A1"));
        assert!(formula_contains("'Sheet 1'!$A$1+B1", "A1"));
        assert!(!format_contains("10.00", "0.0"));
        assert!(format_contains("#,##0.00", "0.00"));
        assert!(!scratch_contains(
            r#"{"targets":[{"name":"motion_movesteps","variables":{"x":["diem",0]},"blocks":{}}]}"#,
            "motion_movesteps"
        ));
        assert!(scratch_contains(
            r#"{"targets":[{"blocks":{"a":{"opcode":"motion_movesteps"}}}]}"#,
            "motion_movesteps"
        ));
        assert!(scratch_contains(
            r#"{"targets":[{"blocks":{"a":{"opcode":"looks_say","inputs":{"MESSAGE":[1,[10,"Xin chào lớp"]]}}}}]}"#,
            "Xin chào"
        ));
        let docx = zip_stored(&[(
            "word/document.xml",
            "<w:document><w:body><w:p><w:r><w:t>Heading giả trong nội dung</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr><w:r><w:t>Title giả</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:tbl></w:tbl></w:tc></w:tr></w:tbl></w:body></w:document>".as_bytes(),
        )]);
        let zip = unzip_limited(&docx).unwrap();
        assert!(heading_texts(&zip).is_empty());
    }

    #[test]
    fn inflate_fixed_and_stored_blocks() {
        // Stored block: final=1,type=00, align, LEN=3, NLEN, "abc".
        let stored = [0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c'];
        assert_eq!(inflate_raw(&stored, 3).unwrap(), b"abc");
        // Dữ liệu deflate-raw của "hello hello hello" tạo bằng zlib.
        let compressed = [203, 72, 205, 201, 201, 87, 200, 64, 144, 0];
        assert_eq!(inflate_raw(&compressed, 17).unwrap(), b"hello hello hello");
        assert!(inflate_raw(&compressed, 4).is_err());
    }
}
