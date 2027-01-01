//! Thi thực hành hỗn hợp (đợt 3): cấu hình phần thực hành, kiểm tra tự
//! động các yêu cầu chắc chắn trong file Word/Excel/PowerPoint/Scratch/
//! LibreOffice và mô hình tiêu chí để giáo viên quyết định điểm cuối.
//!
//! Kiểm tra tự động chỉ kết luận những điều đọc được chắc chắn từ cấu
//! trúc file (đủ file đúng tên, trang tính, giá trị/công thức/định dạng
//! cơ bản, tiêu đề/bảng/hình/danh sách). Điểm tự động là điểm gợi ý theo
//! từng tiêu chí; giáo viên chấm tiêu chí mới là điểm thực hành cuối.
//!
//! Mỗi kiểm tra có ba trạng thái: đạt, chưa đạt (đọc chắc chắn và không
//! khớp yêu cầu) và không kết luận được (file hỏng/giả cấu trúc/quá lớn,
//! giá trị cache của công thức có thể cũ, trang tính đang ẩn...). Trạng
//! thái không kết luận được không cộng điểm gợi ý và không đồng nghĩa
//! chưa đạt: giáo viên mở file chấm tay, quyết định điểm cuối.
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

/// Trạng thái một kiểm tra tự động. `Inconclusive` (không kết luận được)
/// phân biệt với `Failed` (chưa đạt): file không đọc chắc chắn được thì
/// không gợi ý 0 điểm như bài làm sai, giáo viên mở file chấm tay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PracticalCheckStatus {
    Passed,
    #[default]
    Failed,
    Inconclusive,
}

impl PracticalCheckStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
        }
    }
    pub fn label_vi(&self) -> &'static str {
        match self {
            Self::Passed => "Đạt",
            Self::Failed => "Chưa đạt",
            Self::Inconclusive => "Không kết luận được",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticalCheckResult {
    pub check_id: String,
    pub criterion_id: String,
    pub label: String,
    /// Tương thích ngược: chỉ đúng khi `status == Passed`. Muốn phân
    /// biệt chưa đạt với không kết luận được phải đọc `status`.
    pub passed: bool,
    pub status: PracticalCheckStatus,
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
    /// Kiểm tra không kết luận được đóng góp 0 vào gợi ý này nhưng
    /// không phải điểm 0 của học sinh; giáo viên quyết định cuối.
    pub auto_milli: i64,
    pub auto_by_criterion: Vec<(String, i64)>,
    /// Số kiểm tra không kết luận được, cần giáo viên mở file chấm tay.
    pub inconclusive_checks: usize,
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
    // Bỏ thẻ phiên âm Excel <rPh>...</rPh> (kể cả có tiền tố không
    // gian tên): nội dung phiên âm không phải giá trị ô, để lại sẽ
    // dính vào mã học sinh/chuỗi kiểm tra khi Excel lưu lại phiếu.
    loop {
        let mut found = None;
        let mut search = 0usize;
        while let Some(rel) = marked[search..].find('<') {
            let start = search + rel;
            let tail = &marked[start + 1..];
            let name_len = tail
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(tail.len());
            let name = &tail[..name_len];
            let local = name.rsplit(':').next().unwrap_or(name);
            if local == "rPh" {
                found = Some((start, name.to_string()));
                break;
            }
            search = start + 1;
        }
        let Some((start, name)) = found else { break };
        let Some(open_end_rel) = marked[start..].find('>') else {
            break;
        };
        let open_end = start + open_end_rel;
        if marked[..open_end].ends_with('/') {
            marked.replace_range(start..=open_end, " ");
            continue;
        }
        let close = format!("</{name}>");
        let Some(end_rel) = marked[open_end..].find(&close) else {
            // Thẻ phiên âm không đóng: bỏ từ thẻ mở tới hết để không
            // lọt phiên âm vào giá trị ô.
            marked.truncate(start);
            break;
        };
        let end = open_end + end_rel + close.len();
        marked.replace_range(start..end, " ");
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

/// Chuẩn hóa mã định dạng số Excel/ODS để so sánh theo ý nghĩa, không
/// chỉ theo chuỗi: bỏ màu `[Red]`, điều kiện `[>=100]`, mã ngôn ngữ
/// trong `[$₫-vi-VN]` (giữ ký hiệu tiền), dấu ngoặc kép quanh chữ
/// literal, ký tự đệm `_x`/`*x` và gạch chéo thoát `\x`. Đoạn âm/dương
/// ngăn bằng `;` giữ nguyên để xét từng đoạn.
fn normalize_format_code(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for inner in chars.by_ref() {
                    if inner == '"' {
                        break;
                    }
                    out.push(inner);
                }
            }
            '\\' => {
                if let Some(inner) = chars.next() {
                    out.push(inner);
                }
            }
            '[' => {
                let mut inner = String::new();
                for ch in chars.by_ref() {
                    if ch == ']' {
                        break;
                    }
                    inner.push(ch);
                }
                // [$₫-vi-VN] / [$$-409]: phần trước '-' là ký hiệu tiền.
                // [h]/[m]/[s] là giờ/phút/giây tích lũy, giữ lại.
                if let Some(rest) = inner.strip_prefix('$') {
                    let symbol = rest.split('-').next().unwrap_or("");
                    out.push_str(if symbol.is_empty() { "$" } else { symbol });
                } else if matches!(inner.to_ascii_lowercase().as_str(), "h" | "m" | "s") {
                    out.push_str(&inner);
                }
            }
            '_' | '*' => {
                // _(...) đệm khoảng trắng, *x lặp ký tự: bỏ cả ký tự sau.
                let _ = chars.next();
            }
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out.to_lowercase()
}

#[derive(Default, PartialEq, Debug)]
struct FormatFeatures {
    percent: bool,
    /// Ký hiệu tiền chuẩn hóa: "₫", "$", "€", "£", "¥" hoặc "".
    currency: String,
    /// Số chữ số thập phân sau dấu chấm trong mẫu số, nếu có mẫu số.
    decimals: Option<usize>,
    thousands: bool,
    date: bool,
    time: bool,
    has_day: bool,
    has_month: bool,
    has_year: bool,
}

fn format_features(normalized: &str) -> FormatFeatures {
    // Chỉ xét đoạn đầu (số dương); các đoạn sau là số âm/0/chữ.
    let part = normalized.split(';').next().unwrap_or("");
    let mut f = FormatFeatures::default();
    f.percent = part.contains('%');
    for (symbol, canonical) in [
        ("vnđ", "₫"),
        ("vnd", "₫"),
        ("₫", "₫"),
        ("đồng", "₫"),
        ("đ", "₫"),
        ("$", "$"),
        ("€", "€"),
        ("£", "£"),
        ("¥", "¥"),
    ] {
        if part.contains(symbol) {
            f.currency = canonical.to_string();
            break;
        }
    }
    f.thousands = part.contains("#,##") || part.contains("#.##");
    if let Some(dot) = part.find('.') {
        let decimals = part[dot + 1..]
            .chars()
            .take_while(|c| matches!(c, '0' | '#' | '?'))
            .count();
        // Dấu chấm trong dd.mm.yyyy không phải thập phân.
        if decimals > 0
            && part[..dot]
                .chars()
                .last()
                .is_some_and(|c| "0#?".contains(c))
        {
            f.decimals = Some(decimals);
        }
    } else if part.chars().any(|c| "0#?".contains(c)) && !part.chars().any(|c| "dmyhs".contains(c))
    {
        f.decimals = Some(0);
    }
    // Mẫu ngày/giờ: chữ d/m/y/h/s đứng ngoài literal tiền tệ. 'm' một
    // mình là tháng hoặc phút; có d hoặc y kèm thì là ngày, có h/s kèm
    // thì là giờ. Mẫu tiền/phần trăm thuần không chứa các chữ này sau
    // khi đã bỏ literal trong ngoặc kép ở bước chuẩn hóa... trừ "vnđ"
    // (chứa đ, không phải d) nên không lẫn.
    let letters: String = part.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    f.has_day = letters.contains('d');
    f.has_year = letters.contains('y');
    f.has_month = letters.contains('m') && (f.has_day || f.has_year);
    f.date = f.has_day || f.has_year;
    f.time = letters.contains('h')
        || letters.contains('s')
        || (letters.contains('m') && part.contains(':'));
    f
}

fn format_contains(format: &str, expected: &str) -> bool {
    let format = normalize_format_code(format);
    let expected_raw = fold_text(expected);
    let expected = normalize_format_code(expected);
    if format.is_empty() || expected.is_empty() {
        return false;
    }
    if format == expected {
        return true;
    }
    // Yêu cầu viết bằng lời: "tiền tệ", "phần trăm", "ngày", "giờ".
    let actual = format_features(&format);
    match expected_raw.as_str() {
        "tiền tệ" | "tien te" | "currency" | "tiền" => return !actual.currency.is_empty(),
        "phần trăm" | "phan tram" | "percent" | "percentage" | "%" => return actual.percent,
        "ngày" | "ngay" | "date" | "ngày tháng" => return actual.date,
        "giờ" | "gio" | "time" | "thời gian" => return actual.time,
        _ => {}
    }
    // Khớp theo đoạn định dạng có biên ; hoặc đầu/cuối, tránh 0.0 khớp
    // trong 10.00 một cách vô nghĩa; vẫn cho phép #,##0.00 chứa 0.00.
    if format.split(';').any(|part| {
        part == expected
            || part.ends_with(&expected)
                && part[..part.len() - expected.len()]
                    .chars()
                    .last()
                    .map(|c| !c.is_ascii_digit())
                    .unwrap_or(true)
    }) {
        return true;
    }
    // Khớp theo ý nghĩa: cùng loại (phần trăm/tiền/ngày), cùng ký hiệu
    // tiền nếu yêu cầu nêu rõ, cùng số chữ số thập phân nếu yêu cầu có
    // mẫu số. Thứ tự ngày-tháng-năm và dấu ngăn cách được phép khác
    // (mẫu dựng sẵn mm-dd-yy hiển thị dd/mm/yyyy theo vùng Việt Nam),
    // chi tiết kết quả vẫn ghi mã định dạng thật để giáo viên xem lại.
    let want = format_features(&expected);
    if want.date {
        return actual.date
            && (!want.has_day || actual.has_day)
            && (!want.has_month || actual.has_month)
            && (!want.has_year || actual.has_year);
    }
    if want.time && !want.date {
        return actual.time;
    }
    if want.percent {
        return actual.percent && want.decimals.is_none_or(|d| actual.decimals == Some(d));
    }
    if !want.currency.is_empty() {
        return actual.currency == want.currency
            && want.decimals.is_none_or(|d| actual.decimals == Some(d))
            && (!want.thousands || actual.thousands);
    }
    // Mẫu số thuần: không cho định dạng phần trăm đạt yêu cầu số thuần.
    if want.decimals.is_some() && !actual.percent {
        return want.decimals == actual.decimals && (!want.thousands || actual.thousands);
    }
    false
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
    // Bản ghi cuối ZIP phải khép đúng cuối file (kể cả chú thích), một
    // đĩa duy nhất, số thành phần hai trường khớp nhau và mục lục
    // trung tâm kết thúc ngay trước bản ghi cuối. Lệch các điều này là
    // file giả cấu trúc/bị cắt ghép, không chấm gợi ý.
    let comment_len = read_u16(data, eocd + 20).unwrap_or(0) as usize;
    if eocd + 22 + comment_len != data.len()
        || read_u16(data, eocd + 4) != Some(0)
        || read_u16(data, eocd + 6) != Some(0)
        || read_u16(data, eocd + 8) != read_u16(data, eocd + 10)
    {
        return Err("Cấu trúc cuối gói ZIP không hợp lệ.".into());
    }
    let count = read_u16(data, eocd + 10).unwrap_or(0) as usize;
    let central_size = read_u32(data, eocd + 12).unwrap_or(0) as usize;
    let central_offset = read_u32(data, eocd + 16).unwrap_or(0) as usize;
    if count == 0 || count > 4096 {
        return Err("Số thành phần trong gói ZIP vượt giới hạn an toàn.".into());
    }
    if central_offset
        .checked_add(central_size)
        .map_or(true, |end| end != eocd)
    {
        return Err("Mục lục ZIP không khớp vị trí khai báo.".into());
    }
    let mut map = HashMap::new();
    let mut names = Vec::new();
    let mut total = 0usize;
    let mut at = central_offset;
    for _ in 0..count {
        if read_u32(data, at) != Some(0x0201_4b50) {
            return Err("Mục lục ZIP bị hỏng.".into());
        }
        let flags = read_u16(data, at + 8).ok_or("ZIP hỏng")?;
        if flags & 0x0001 != 0 {
            return Err("File ZIP có thành phần mã hóa, không đọc chắc chắn được.".into());
        }
        let method = read_u16(data, at + 10).ok_or("ZIP hỏng")?;
        let expected_crc = read_u32(data, at + 16).ok_or("ZIP hỏng")?;
        let compressed_size = read_u32(data, at + 20).ok_or("ZIP hỏng")? as usize;
        let uncompressed_size = read_u32(data, at + 24).ok_or("ZIP hỏng")? as usize;
        if compressed_size == u32::MAX as usize
            || uncompressed_size == u32::MAX as usize
            || read_u16(data, at + 34) != Some(0)
        {
            return Err("File dùng ZIP64/nhiều đĩa, vượt phạm vi kiểm tra chắc chắn.".into());
        }
        let name_len = read_u16(data, at + 28).ok_or("ZIP hỏng")? as usize;
        let extra_len = read_u16(data, at + 30).ok_or("ZIP hỏng")? as usize;
        let comment_len = read_u16(data, at + 32).ok_or("ZIP hỏng")? as usize;
        let local_offset = read_u32(data, at + 42).ok_or("ZIP hỏng")? as usize;
        let name_start = at + 46;
        let name_end = name_start.checked_add(name_len).ok_or("ZIP hỏng")?;
        let name = String::from_utf8_lossy(data.get(name_start..name_end).ok_or("ZIP hỏng")?)
            .replace('\\', "/");
        at = name_end + extra_len + comment_len;
        if name.is_empty()
            || name.contains("../")
            || name.starts_with('/')
            || name.contains(':')
            || name.chars().any(|c| c.is_control())
        {
            return Err(format!("Tên thành phần '{name}' trong gói không hợp lệ."));
        }
        if name.ends_with('/') {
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
        // Đầu mục cục bộ phải khớp mục lục trung tâm (tên, cách nén);
        // dung lượng/CRC cục bộ có thể bằng 0 khi dùng data descriptor
        // (cờ bit 3, LibreOffice/Java hay ghi) nên chỉ đối chiếu khi
        // chúng khác 0. CRC cuối cùng luôn kiểm trên dữ liệu giải nén.
        let local_flags = read_u16(data, local_offset + 6).ok_or("ZIP hỏng")?;
        let local_method = read_u16(data, local_offset + 8).ok_or("ZIP hỏng")?;
        let local_crc = read_u32(data, local_offset + 14).ok_or("ZIP hỏng")?;
        let local_compressed = read_u32(data, local_offset + 18).ok_or("ZIP hỏng")? as usize;
        let local_uncompressed = read_u32(data, local_offset + 22).ok_or("ZIP hỏng")? as usize;
        if local_flags & 0x0001 != 0
            || local_method != method
            || (local_crc != 0 && local_crc != expected_crc)
            || (local_compressed != 0 && local_compressed != compressed_size)
            || (local_uncompressed != 0 && local_uncompressed != uncompressed_size)
        {
            return Err(format!(
                "Đầu mục cục bộ của '{name}' không khớp mục lục ZIP."
            ));
        }
        let local_name_len = read_u16(data, local_offset + 26).ok_or("ZIP hỏng")? as usize;
        let local_extra_len = read_u16(data, local_offset + 28).ok_or("ZIP hỏng")? as usize;
        let local_name_start = local_offset + 30;
        let local_name_end = local_name_start
            .checked_add(local_name_len)
            .ok_or("ZIP hỏng")?;
        let local_name = String::from_utf8_lossy(
            data.get(local_name_start..local_name_end)
                .ok_or("ZIP hỏng")?,
        )
        .replace('\\', "/");
        if local_name != name {
            return Err(format!(
                "Tên thành phần cục bộ '{local_name}' không khớp mục lục ZIP."
            ));
        }
        let data_start = local_name_end + local_extra_len;
        let data_end = data_start.checked_add(compressed_size).ok_or("ZIP hỏng")?;
        if data_end > central_offset {
            return Err(format!("Dữ liệu thành phần '{name}' tràn vào mục lục ZIP."));
        }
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
        if crc32(&content) != expected_crc {
            return Err(format!(
                "Thành phần '{name}' sai CRC-32, file hỏng hoặc bị sửa cấu trúc."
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
    if at != eocd {
        return Err("Mục lục ZIP đọc không hết đúng vị trí khai báo.".into());
    }
    Ok(ZipEntries { map, names })
}

/// Trích đúng một thành phần theo tên file cuối đường dẫn trong ZIP
/// (dùng cho gói cập nhật chứa `MayTram.exe` ở gốc hoặc trong thư mục
/// con). Bộ đọc ZIP dùng chung đã chống zip bomb, CRC sai, trùng tên,
/// tên trỏ ra ngoài và thành phần mã hóa; có hai file cùng tên ở hai
/// thư mục thì từ chối thay vì đoán file nào là bản đúng.
pub fn extract_zip_entry_by_basename(
    data: &[u8],
    basename: &str,
) -> Result<(String, Vec<u8>), String> {
    let zip = unzip_limited(data)?;
    let wanted = basename.to_ascii_lowercase();
    let matches: Vec<&String> = zip
        .names
        .iter()
        .filter(|name| {
            name.rsplit('/')
                .next()
                .is_some_and(|last| last.to_ascii_lowercase() == wanted)
        })
        .collect();
    match matches.as_slice() {
        [] => Err(format!(
            "Gói ZIP không chứa {basename}. Thầy chọn đúng gói QLPM-AI hoặc file {basename}."
        )),
        [name] => {
            let content = zip
                .map
                .get(&name.to_ascii_lowercase())
                .cloned()
                .ok_or_else(|| format!("Không đọc được {name} trong gói ZIP."))?;
            Ok(((*name).clone(), content))
        }
        many => Err(format!(
            "Gói ZIP chứa {} file {basename} ở các thư mục khác nhau ({}); thầy giải nén rồi chọn đúng một file {basename}.",
            many.len(),
            many.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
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
    fn has(&self, name: &str) -> bool {
        self.map.contains_key(&name.to_ascii_lowercase())
    }
}

/// XML của part chính phải có đúng thẻ gốc của định dạng; một file chữ
/// thường nén ZIP rồi đổi tên thành word/document.xml không được chấm
/// như văn bản Word. Khai báo thực thể riêng (DOCTYPE/ENTITY) cũng
/// không kết luận vì bộ đọc đơn giản không mở rộng thực thể an toàn.
fn xml_root_ok(xml: &str, roots: &[&str]) -> bool {
    let head = xml.trim_start_matches('\u{feff}').trim_start();
    if !head.starts_with('<') || head.to_ascii_lowercase().contains("<!entity") {
        return false;
    }
    roots.iter().any(|root| {
        head.contains(&format!("<{root}>"))
            || head.contains(&format!("<{root} "))
            || head.contains(&format!("<{root}\t"))
            || head.contains(&format!("<{root}\n"))
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PackageKind {
    Word,
    Excel,
    PowerPoint,
    Odf,
    Scratch,
    Unknown,
}

fn package_kind(zip: &ZipEntries) -> PackageKind {
    if zip
        .text("word/document.xml")
        .is_some_and(|xml| xml_root_ok(&xml, &["w:document"]))
    {
        PackageKind::Word
    } else if zip
        .text("xl/workbook.xml")
        .is_some_and(|xml| xml_root_ok(&xml, &["workbook"]))
    {
        PackageKind::Excel
    } else if zip
        .text("ppt/presentation.xml")
        .is_some_and(|xml| xml_root_ok(&xml, &["p:presentation"]))
    {
        PackageKind::PowerPoint
    } else if zip
        .text("content.xml")
        .is_some_and(|xml| xml_root_ok(&xml, &["office:document-content", "office:document"]))
    {
        PackageKind::Odf
    } else if zip.has("project.json") {
        PackageKind::Scratch
    } else {
        PackageKind::Unknown
    }
}

/// Kiểm cấu trúc gói trước khi chấm một loại kiểm tra. Trả về lý do
/// không kết luận được khi thiếu part chính, part chính sai thẻ gốc,
/// hoặc đuôi file không khớp nội dung gói (đổi đuôi file khác loại).
/// Đuôi lạ không nằm trong danh sách thì chỉ xét part chính theo loại
/// kiểm tra, vì tên file do giáo viên đặt.
fn validate_package_for_check(
    zip: &ZipEntries,
    relative_path: &str,
    kind: &str,
) -> Result<(), String> {
    let package = package_kind(zip);
    let extension = relative_path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let by_extension = match extension.as_str() {
        "docx" | "docm" => Some(PackageKind::Word),
        "xlsx" | "xlsm" | "xlsb" => Some(PackageKind::Excel),
        "pptx" | "pptm" => Some(PackageKind::PowerPoint),
        "odt" | "ods" | "odp" | "odg" => Some(PackageKind::Odf),
        "sb3" => Some(PackageKind::Scratch),
        _ => None,
    };
    if let Some(want) = by_extension {
        if package != want {
            return Err(format!(
                "Đuôi file .{extension} không khớp cấu trúc gói bên trong (thiếu/sai part chính), có thể là file đổi đuôi hoặc hỏng."
            ));
        }
    }
    let (ok, main_part) = match kind {
        "doc_contains"
        | "doc_heading_contains"
        | "doc_table_count"
        | "doc_image_count"
        | "doc_list_count" => (
            matches!(package, PackageKind::Word | PackageKind::Odf),
            "word/document.xml hoặc content.xml (ODF)",
        ),
        "sheet_exists" | "cell_value" | "cell_formula_contains" | "cell_format_contains" => (
            matches!(package, PackageKind::Excel | PackageKind::Odf),
            "xl/workbook.xml hoặc content.xml (ODS)",
        ),
        "ppt_slide_count" | "ppt_contains" => (
            matches!(package, PackageKind::PowerPoint | PackageKind::Odf),
            "ppt/presentation.xml hoặc content.xml (ODP)",
        ),
        "scratch_contains" => (package == PackageKind::Scratch, "project.json"),
        _ => (true, ""),
    };
    if !ok {
        return Err(format!(
            "File thiếu part chính {main_part} hợp lệ nên không chấm tự động chắc chắn."
        ));
    }
    if kind == "scratch_contains" {
        let project = zip.text("project.json").unwrap_or_default();
        if !valid_scratch_project(&project) {
            return Err(
                "project.json của Scratch không phải JSON dự án hợp lệ (thiếu targets/blocks)."
                    .into(),
            );
        }
    }
    Ok(())
}

/// JSON tối thiểu phải phân tích được và có cấu trúc dự án Scratch
/// (targets là mảng, mỗi target có blocks). Chuỗi chữ thường chứa mã
/// khối lệnh không được tính là dự án.
fn valid_scratch_project(project: &str) -> bool {
    fn skip_ws(bytes: &[u8], at: &mut usize) {
        while bytes.get(*at).is_some_and(|b| b.is_ascii_whitespace()) {
            *at += 1;
        }
    }
    fn parse_value(bytes: &[u8], at: &mut usize, depth: usize) -> bool {
        if depth > 200 {
            return false;
        }
        skip_ws(bytes, at);
        match bytes.get(*at) {
            Some(b'{') => {
                *at += 1;
                skip_ws(bytes, at);
                if bytes.get(*at) == Some(&b'}') {
                    *at += 1;
                    return true;
                }
                loop {
                    if !parse_value(bytes, at, depth + 1) {
                        return false;
                    }
                    skip_ws(bytes, at);
                    if bytes.get(*at) != Some(&b':') {
                        return false;
                    }
                    *at += 1;
                    if !parse_value(bytes, at, depth + 1) {
                        return false;
                    }
                    skip_ws(bytes, at);
                    match bytes.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b'}') => {
                            *at += 1;
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            Some(b'[') => {
                *at += 1;
                skip_ws(bytes, at);
                if bytes.get(*at) == Some(&b']') {
                    *at += 1;
                    return true;
                }
                loop {
                    if !parse_value(bytes, at, depth + 1) {
                        return false;
                    }
                    skip_ws(bytes, at);
                    match bytes.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b']') => {
                            *at += 1;
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            Some(b'"') => {
                *at += 1;
                while let Some(&b) = bytes.get(*at) {
                    *at += 1;
                    match b {
                        b'\\' => *at += 1,
                        b'"' => return true,
                        0..=0x1f => return false,
                        _ => {}
                    }
                }
                false
            }
            Some(b't') => consume(bytes, at, b"true"),
            Some(b'f') => consume(bytes, at, b"false"),
            Some(b'n') => consume(bytes, at, b"null"),
            Some(b'-' | b'0'..=b'9') => {
                let start = *at;
                while bytes
                    .get(*at)
                    .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    *at += 1;
                }
                std::str::from_utf8(&bytes[start..*at]).is_ok_and(|n| n.parse::<f64>().is_ok())
            }
            _ => false,
        }
    }
    fn consume(bytes: &[u8], at: &mut usize, word: &[u8]) -> bool {
        if bytes[*at..].starts_with(word) {
            *at += word.len();
            true
        } else {
            false
        }
    }
    let bytes = project.as_bytes();
    let mut at = 0usize;
    skip_ws(bytes, &mut at);
    if bytes.get(at) != Some(&b'{') || !parse_value(bytes, &mut at, 0) {
        return false;
    }
    skip_ws(bytes, &mut at);
    at == bytes.len() && project.contains("\"targets\"") && project.contains("\"blocks\"")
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
        while let Some(at) = find_tag(rest, "<w:style") {
            let tail = &rest[at..];
            let Some(tag_end) = tail.find('>') else { break };
            if tail[..tag_end].ends_with('/') {
                rest = &tail[tag_end + 1..];
                continue;
            }
            let Some(end) = tail.find("</w:style>") else {
                break;
            };
            let block = &tail[..end];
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
    /// Ghi chú đọc được chắc chắn, ví dụ ô thuộc vùng gộp.
    note: String,
    /// Lý do không kết luận được mọi kiểm tra trên ô này (ví dụ chỉ số
    /// chuỗi dùng chung hỏng), khác với ô trống/chưa đạt.
    inconclusive: Option<String>,
    has_formula: bool,
    has_cached_value: bool,
    /// Giá trị cache của công thức có thể cũ (fullCalcOnLoad, tính thủ
    /// công, hoặc công thức không có cache): không kết luận đạt/chưa
    /// đạt theo cache, giáo viên mở file để ứng dụng tính lại.
    stale_cache: bool,
    sheet_hidden: bool,
}

#[derive(Clone)]
struct SheetInfo {
    name: String,
    target: String,
    hidden: bool,
}

/// Tìm thẻ mở đúng tên: ký tự ngay sau tên thẻ phải là khoảng trắng,
/// `>` hoặc `/`, tránh `<table:table` khớp `<table:table-cell` và
/// `<sheet` khớp `<sheets>`.
fn find_tag(xml: &str, tag: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(rel) = xml[offset..].find(tag) {
        let at = offset + rel;
        let next = xml.as_bytes().get(at + tag.len()).copied();
        if matches!(
            next,
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'>') | Some(b'/')
        ) {
            return Some(at);
        }
        offset = at + tag.len();
    }
    None
}

/// Kiểu bảng ODF đang ẩn: style family="table" có
/// table:table-properties table:display="false".
fn odf_hidden_table_styles(zip: &ZipEntries) -> HashSet<String> {
    let mut hidden = HashSet::new();
    for part in ["content.xml", "styles.xml"] {
        let Some(xml) = zip.text(part) else { continue };
        let mut rest = xml.as_str();
        while let Some(at) = find_tag(rest, "<style:style") {
            let tail = &rest[at..];
            let Some(tag_end) = tail.find('>') else { break };
            let tag = &tail[..tag_end];
            if tag.ends_with('/') {
                rest = &tail[tag_end + 1..];
                continue;
            }
            let end = tail.find("</style:style>").unwrap_or(tail.len());
            if attr_value(tag, &["style:family"]).as_deref() == Some("table")
                && tail[..end].contains("table:display=\"false\"")
            {
                if let Some(name) = attr_value(tag, &["style:name"]) {
                    hidden.insert(name);
                }
            }
            rest = &tail[end..];
        }
    }
    hidden
}

fn excel_sheets(zip: &ZipEntries) -> Result<Vec<SheetInfo>, String> {
    // ODF Calc: table:table table:name; bảng ẩn qua kiểu bảng
    // table:display="false".
    if zip.text("xl/workbook.xml").is_none() {
        if let Some(content) = zip.text("content.xml") {
            let hidden_styles = odf_hidden_table_styles(zip);
            let mut sheets = Vec::new();
            let mut rest = content.as_str();
            while let Some(at) = find_tag(rest, "<table:table") {
                let tail = &rest[at..];
                let Some(tag_end) = tail.find('>') else { break };
                let tag = &tail[..tag_end];
                if let Some(name) = attr_value(tag, &["table:name", "name"]) {
                    let hidden = attr_value(tag, &["table:style-name"])
                        .is_some_and(|style| hidden_styles.contains(&style));
                    sheets.push(SheetInfo {
                        name,
                        target: String::new(),
                        hidden,
                    });
                }
                rest = &tail[tag_end + 1..];
            }
            if !sheets.is_empty() {
                return Ok(sheets);
            }
            return Err("File ODS không có trang tính đọc được.".into());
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
            let target = target.split('#').next().unwrap_or("").replace('\\', "/");
            let normalized = if let Some(rest) = target.strip_prefix('/') {
                rest.to_string()
            } else if target.starts_with("xl/") {
                target
            } else {
                // Đường dẫn tương đối so với xl/, gồm cả ../xl/...
                let mut parts: Vec<&str> = vec!["xl"];
                for part in target.split('/') {
                    match part {
                        "" | "." => {}
                        ".." => {
                            parts.pop();
                        }
                        part => parts.push(part),
                    }
                }
                parts.join("/")
            };
            rel_targets.insert(id, normalized.replace('\\', "/"));
        }
        rest = &tail[end + 1..];
    }
    let mut sheets = Vec::new();
    let mut rest = workbook.as_str();
    while let Some(at) = find_tag(rest, "<sheet") {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[..end];
        if let Some(name) = attr_value(tag, &["name"]) {
            let rid = attr_value(tag, &["r:id", "id"]).unwrap_or_default();
            let target = rel_targets
                .get(&rid)
                .cloned()
                .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", sheets.len() + 1));
            // state="hidden"/"veryHidden": trang tính có nhưng đang ẩn,
            // không tính đạt như trang tính hiện bình thường.
            let hidden = matches!(
                attr_value(tag, &["state"]).as_deref(),
                Some("hidden") | Some("veryHidden")
            );
            sheets.push(SheetInfo {
                name,
                target,
                hidden,
            });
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

/// Đọc toàn bộ hàng của trang tính đầu tiên trong file .xlsx (phiếu chấm
/// giáo viên tải lên sau khi chấm offline bằng Excel/LibreOffice).
/// Ô số giữ nguyên dạng chữ của giá trị đã lưu; ô chuỗi dùng chung /
/// inlineStr giải mã thành văn bản. Giới hạn zip dùng chung bộ đọc
/// an toàn của kiểm tra thực hành (chống zip bomb, CRC, trùng thành phần).
pub fn read_xlsx_first_sheet_rows(data: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let zip = unzip_limited(data)?;
    let sheets = excel_sheets(&zip)?;
    let sheet = sheets
        .first()
        .ok_or_else(|| "File Excel không có trang tính đọc được.".to_string())?;
    let xml = zip
        .text(&sheet.target)
        .ok_or_else(|| "Không đọc được trang tính đầu tiên của file Excel.".to_string())?;
    if !xml_root_ok(&xml, &["worksheet"]) {
        return Err("Trang tính đầu tiên thiếu thẻ gốc worksheet hợp lệ.".into());
    }
    let shared = shared_strings(&zip);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Option<usize> = None;
    let mut next_col = 0usize;
    let mut rest = xml.as_str();
    loop {
        let row_at = find_tag(rest, "<row");
        let cell_at = find_tag(rest, "<c");
        let (at, is_row) = match (row_at, cell_at) {
            (Some(r), Some(c)) if r < c => (r, true),
            (Some(_), Some(c)) => (c, false),
            (Some(r), None) => (r, true),
            (None, Some(c)) => (c, false),
            (None, None) => break,
        };
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let tag = &tail[..tag_end];
        if is_row {
            current_row = Some(
                attr_value(tag, &["r"])
                    .and_then(|r| r.parse::<usize>().ok())
                    .filter(|r| *r >= 1)
                    .map(|r| r - 1)
                    .unwrap_or_else(|| current_row.map_or(0, |r| r + 1)),
            );
            next_col = 0;
            rest = &tail[tag_end + 1..];
            continue;
        }
        let (col, row) = match attr_value(tag, &["r"]).and_then(|r| parse_cell_ref(&r)) {
            Some(position) => position,
            None => (next_col, current_row.unwrap_or(0)),
        };
        next_col = col + 1;
        if row > 100_000 || col > 256 {
            return Err("Phiếu chấm Excel có hàng/cột vượt giới hạn an toàn.".into());
        }
        let (body, advance) = if tag.ends_with('/') {
            ("", tag_end + 1)
        } else {
            match tail.find("</c>") {
                Some(end) => (&tail[tag_end + 1..end], end + 4),
                None => break,
            }
        };
        let raw_value = extract_element_text(body, "v");
        let inline = extract_element_text(body, "is");
        let cell_type = attr_value(tag, &["t"]).unwrap_or_default();
        let value = if cell_type == "s" {
            raw_value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|idx| shared.get(idx).cloned())
                .ok_or_else(|| {
                    "Phiếu chấm Excel trỏ tới chuỗi dùng chung không tồn tại.".to_string()
                })?
        } else if cell_type == "inlineStr" || !inline.is_empty() {
            inline
        } else if cell_type == "b" {
            if raw_value.trim() == "1" {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        } else {
            raw_value.trim().to_string()
        };
        while rows.len() <= row {
            rows.push(Vec::new());
        }
        while rows[row].len() <= col {
            rows[row].push(String::new());
        }
        rows[row][col] = value;
        rest = &tail[advance..];
    }
    Ok(rows)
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
        ("5", "$#,##0_);($#,##0)"),
        ("6", "$#,##0_);[Red]($#,##0)"),
        ("7", "$#,##0.00_);($#,##0.00)"),
        ("8", "$#,##0.00_);[Red]($#,##0.00)"),
        ("9", "0%"),
        ("10", "0.00%"),
        ("11", "0.00E+00"),
        ("12", "# ?/?"),
        ("13", "# ??/??"),
        ("14", "mm-dd-yy"),
        ("15", "d-mmm-yy"),
        ("16", "d-mmm"),
        ("17", "mmm-yy"),
        ("18", "h:mm AM/PM"),
        ("19", "h:mm:ss AM/PM"),
        ("20", "h:mm"),
        ("21", "h:mm:ss"),
        ("22", "m/d/yy h:mm"),
        // 27-36, 50-58: ngày/giờ theo vùng, ý nghĩa vẫn là ngày/giờ.
        ("27", "yyyy-mm-dd"),
        ("28", "yyyy-mm-dd"),
        ("29", "yyyy-mm-dd"),
        ("30", "m/d/yy"),
        ("31", "yyyy-mm-dd"),
        ("32", "h:mm"),
        ("33", "h:mm:ss"),
        ("34", "yyyy-mm-dd"),
        ("35", "yyyy-mm-dd"),
        ("36", "yyyy-mm-dd"),
        ("37", "#,##0 ;(#,##0)"),
        ("38", "#,##0 ;[Red](#,##0)"),
        ("39", "#,##0.00;(#,##0.00)"),
        ("40", "#,##0.00;[Red](#,##0.00)"),
        ("41", "_(* #,##0_);_(* (#,##0);_(* \"-\"??_);_(@_)"),
        ("42", "_($* #,##0_);_($* (#,##0);_($* \"-\"??_);_(@_)"),
        ("43", "_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)"),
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

fn col_letters(mut col: usize) -> String {
    // col 0-based -> A, B, ..., Z, AA...
    let mut letters = Vec::new();
    loop {
        letters.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    letters.iter().rev().collect()
}

fn cell_ref_of(col: usize, row: usize) -> String {
    format!("{}{}", col_letters(col), row + 1)
}

/// Dịch tham chiếu tương đối trong công thức dùng chung (shared
/// formula khi kéo fill xuống/ngang): ô đích lệch (dcol, drow) so với
/// ô chủ thì mọi tham chiếu không có `$` dịch theo, `$A$1` giữ nguyên,
/// `$A1` chỉ dịch hàng, `A$1` chỉ dịch cột. Không dịch tên hàm
/// (LOG10(), chuỗi trong ngoặc kép, tên sheet trước dấu `!`.
fn translate_formula(formula: &str, dcol: i64, drow: i64) -> String {
    if dcol == 0 && drow == 0 {
        return formula.to_string();
    }
    let bytes = formula.as_bytes();
    let mut out = String::with_capacity(formula.len());
    let mut i = 0usize;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_string {
            out.push(c);
            if c == '"' {
                if bytes.get(i + 1) == Some(&b'"') {
                    out.push('"');
                    i += 2;
                    continue;
                }
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        // Bắt đầu một tham chiếu có thể: [$]Chữ[$]Số, không đứng ngay
        // sau chữ/số/_/. (khi đó là phần của tên khác) và không phải
        // tên sheet (theo sau bởi '!').
        let prev_ok = i == 0
            || !(bytes[i - 1].is_ascii_alphanumeric() || matches!(bytes[i - 1], b'_' | b'.'));
        if prev_ok && (c == '$' || c.is_ascii_alphabetic()) {
            let mut j = i;
            let col_absolute = bytes.get(j) == Some(&b'$');
            if col_absolute {
                j += 1;
            }
            let letters_start = j;
            while bytes.get(j).is_some_and(|b| b.is_ascii_alphabetic()) {
                j += 1;
            }
            let letters = &formula[letters_start..j];
            let row_absolute = bytes.get(j) == Some(&b'$');
            let digits_start = if row_absolute { j + 1 } else { j };
            let mut k = digits_start;
            while bytes.get(k).is_some_and(|b| b.is_ascii_digit()) {
                k += 1;
            }
            let digits = &formula[digits_start..k];
            let after = bytes.get(k).copied();
            if !letters.is_empty()
                && letters.len() <= 3
                && !digits.is_empty()
                && after != Some(b'(')
                && after != Some(b'!')
            {
                if let Some((col, row)) = parse_cell_ref(&format!("{letters}{digits}")) {
                    let new_col = if col_absolute {
                        col as i64
                    } else {
                        col as i64 + dcol
                    };
                    let new_row = if row_absolute {
                        row as i64
                    } else {
                        row as i64 + drow
                    };
                    if new_col >= 0 && new_row >= 0 {
                        if col_absolute {
                            out.push('$');
                        }
                        out.push_str(&col_letters(new_col as usize));
                        if row_absolute {
                            out.push('$');
                        }
                        out.push_str(&(new_row + 1).to_string());
                        i = k;
                        continue;
                    }
                }
            }
        }
        // Sao chép một ký tự UTF-8 nguyên vẹn.
        let ch_len = formula[i..].chars().next().map_or(1, |ch| ch.len_utf8());
        out.push_str(&formula[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn parse_range_ref(raw: &str) -> Option<((usize, usize), (usize, usize))> {
    let mut parts = raw.trim().split(':');
    let first = parse_cell_ref(parts.next()?)?;
    let second = match parts.next() {
        Some(part) => parse_cell_ref(part)?,
        None => first,
    };
    Some((
        (first.0.min(second.0), first.1.min(second.1)),
        (first.0.max(second.0), first.1.max(second.1)),
    ))
}

struct RawCell {
    cell: ExcelCell,
    formula_type: String,
    shared_id: Option<String>,
    formula_ref: Option<String>,
}

fn excel_cell(zip: &ZipEntries, sheet_name: &str, cell_ref: &str) -> Result<ExcelCell, String> {
    // ODF Calc: duyệt hàng/cột của đúng bảng, công thức ở table:formula.
    if zip.text("xl/workbook.xml").is_none() {
        if let Some(content) = zip.text("content.xml") {
            let sheets = excel_sheets(zip)?;
            let sheet = sheets
                .iter()
                .find(|sheet| fold_text(&sheet.name) == fold_text(sheet_name))
                .ok_or_else(|| format!("Không có trang tính '{sheet_name}'."))?;
            let mut cell = odf_cell(zip, &content, sheet_name, cell_ref)?;
            cell.sheet_hidden = sheet.hidden;
            return Ok(cell);
        }
    }
    let sheets = excel_sheets(zip)?;
    let sheet = sheets
        .iter()
        .find(|sheet| fold_text(&sheet.name) == fold_text(sheet_name))
        .ok_or_else(|| format!("Không có trang tính '{sheet_name}'."))?;
    let xml = zip
        .text(&sheet.target)
        .ok_or_else(|| format!("Không đọc được trang tính '{sheet_name}'."))?;
    if !xml_root_ok(&xml, &["worksheet"]) {
        return Err(format!(
            "Trang tính '{sheet_name}' thiếu thẻ gốc worksheet hợp lệ."
        ));
    }
    let (want_col, want_row) =
        parse_cell_ref(cell_ref).ok_or_else(|| format!("Ô '{cell_ref}' không hợp lệ."))?;
    let wanted = cell_ref_of(want_col, want_row);
    let shared = shared_strings(zip);
    let formats = excel_formats(zip);
    // Cache công thức có thể cũ khi workbook yêu cầu tính lại lúc mở
    // (fullCalcOnLoad, thường do chương trình tạo file không tính) hoặc
    // chế độ tính thủ công.
    let workbook = zip.text("xl/workbook.xml").unwrap_or_default();
    let stale_workbook = workbook.contains("fullCalcOnLoad=\"1\"")
        || workbook.contains("fullCalcOnLoad=\"true\"")
        || workbook.contains("calcMode=\"manual\"");

    // Vùng ô gộp: giá trị/công thức/định dạng nằm ở ô góc trên-trái,
    // các ô còn lại trong vùng thường trống hoặc không có thẻ <c>.
    let mut merged_master: Option<String> = None;
    {
        let mut rest = xml.as_str();
        while let Some(at) = find_tag(rest, "<mergeCell") {
            let tail = &rest[at..];
            let Some(tag_end) = tail.find('>') else { break };
            if let Some(range) = attr_value(&tail[..tag_end], &["ref"]) {
                if let Some(((c1, r1), (c2, r2))) = parse_range_ref(&range) {
                    if want_col >= c1 && want_col <= c2 && want_row >= r1 && want_row <= r2 {
                        merged_master = Some(cell_ref_of(c1, r1));
                        break;
                    }
                }
            }
            rest = &tail[tag_end + 1..];
        }
    }
    let effective_ref = merged_master.clone().unwrap_or_else(|| wanted.clone());
    let (eff_col, eff_row) = parse_cell_ref(&effective_ref).unwrap_or((want_col, want_row));

    // Quét mọi ô: cần ô đích, ô chủ của shared formula (fill xuống,
    // các ô sau chỉ ghi <f t="shared" si=".."/>) và ô chủ array
    // formula. Ô thiếu thuộc tính r được suy vị trí theo thứ tự hàng/cột
    // như Excel/LibreOffice vẫn đọc.
    let mut found: Option<RawCell> = None;
    let mut shared_masters: HashMap<String, (usize, usize, String)> = HashMap::new();
    let mut array_masters: Vec<(((usize, usize), (usize, usize)), String)> = Vec::new();
    let mut current_row: Option<usize> = None;
    let mut next_col = 0usize;
    let mut rest = xml.as_str();
    loop {
        let row_at = find_tag(rest, "<row");
        let cell_at = find_tag(rest, "<c");
        let (at, is_row) = match (row_at, cell_at) {
            (Some(r), Some(c)) if r < c => (r, true),
            (Some(_), Some(c)) => (c, false),
            (Some(r), None) => (r, true),
            (None, Some(c)) => (c, false),
            (None, None) => break,
        };
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let tag = &tail[..tag_end];
        if is_row {
            current_row = Some(
                attr_value(tag, &["r"])
                    .and_then(|r| r.parse::<usize>().ok())
                    .filter(|r| *r >= 1)
                    .map(|r| r - 1)
                    .unwrap_or_else(|| current_row.map_or(0, |r| r + 1)),
            );
            next_col = 0;
            rest = &tail[tag_end + 1..];
            continue;
        }
        let (col, row) = match attr_value(tag, &["r"]).and_then(|r| parse_cell_ref(&r)) {
            Some(position) => position,
            None => (next_col, current_row.unwrap_or(0)),
        };
        next_col = col + 1;
        let self_closing = tag.ends_with('/');
        let (body, advance) = if self_closing {
            ("", tag_end + 1)
        } else {
            match tail.find("</c>") {
                Some(end) => (&tail[tag_end + 1..end], end + 4),
                None => break,
            }
        };
        // Công thức gốc giữ nguyên khoảng trắng/chuỗi literal; thẻ <f>
        // có thể mang t="shared"/"array", ref và si.
        let (formula, formula_type, shared_id, formula_ref) = parse_formula_element(body);
        if formula_type == "shared" && !formula.is_empty() {
            if let Some(si) = &shared_id {
                shared_masters.insert(si.clone(), (col, row, formula.clone()));
            }
        }
        if formula_type == "array" && !formula.is_empty() {
            if let Some(range) = formula_ref.as_deref().and_then(parse_range_ref) {
                array_masters.push((range, formula.clone()));
            }
        }
        if col == eff_col && row == eff_row && found.is_none() {
            let raw_value = extract_element_text(body, "v");
            let has_cached_value = body.contains("<v>") || body.contains("<v ");
            let inline = extract_element_text(body, "is");
            let cell_type = attr_value(tag, &["t"]).unwrap_or_default();
            let mut inconclusive = None;
            let value = if cell_type == "s" {
                match raw_value
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|idx| shared.get(idx).cloned())
                {
                    Some(text) => text,
                    None => {
                        inconclusive = Some(format!(
                            "Ô {wanted} trỏ tới chuỗi dùng chung không tồn tại trong file."
                        ));
                        String::new()
                    }
                }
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
            found = Some(RawCell {
                cell: ExcelCell {
                    value,
                    formula: formula.clone(),
                    format,
                    note: String::new(),
                    inconclusive,
                    has_formula: !formula.is_empty()
                        || formula_type == "shared"
                        || formula_type == "array",
                    has_cached_value,
                    stale_cache: false,
                    sheet_hidden: sheet.hidden,
                },
                formula_type,
                shared_id,
                formula_ref,
            });
        }
        rest = &tail[advance..];
    }

    let mut raw = found.unwrap_or_else(|| RawCell {
        cell: ExcelCell {
            format: "General".into(),
            sheet_hidden: sheet.hidden,
            ..Default::default()
        },
        formula_type: String::new(),
        shared_id: None,
        formula_ref: None,
    });
    // Giải shared formula: dịch tham chiếu tương đối từ ô chủ tới ô đích.
    if raw.formula_type == "shared" && raw.cell.formula.is_empty() {
        match raw.shared_id.as_ref().and_then(|si| shared_masters.get(si)) {
            Some((master_col, master_row, master_formula)) => {
                raw.cell.formula = translate_formula(
                    master_formula,
                    eff_col as i64 - *master_col as i64,
                    eff_row as i64 - *master_row as i64,
                );
                raw.cell.has_formula = true;
            }
            None => {
                raw.cell.inconclusive = Some(format!(
                    "Ô {wanted} dùng công thức dùng chung nhưng không tìm thấy ô chủ trong trang tính."
                ));
            }
        }
    }
    // Ô trong vùng array formula nhưng không phải ô chủ: công thức là
    // công thức mảng của cả vùng.
    if raw.cell.formula.is_empty() && !raw.cell.has_formula {
        if let Some((_, array_formula)) = array_masters.iter().find(|(((c1, r1), (c2, r2)), _)| {
            eff_col >= *c1 && eff_col <= *c2 && eff_row >= *r1 && eff_row <= *r2
        }) {
            raw.cell.formula = array_formula.clone();
            raw.cell.has_formula = true;
            raw.cell.note = "ô thuộc vùng công thức mảng".into();
        }
    }
    if let Some(master) = &merged_master {
        if *master != wanted {
            raw.cell.note = format!("ô {wanted} thuộc vùng gộp, giá trị nằm ở ô {master}");
        }
    }
    if raw.formula_type == "shared" {
        if let Some(((c1, r1), (c2, r2))) = raw.formula_ref.as_deref().and_then(parse_range_ref) {
            if eff_col < c1 || eff_col > c2 || eff_row < r1 || eff_row > r2 {
                raw.cell.inconclusive = Some(format!(
                    "Ô {wanted} nằm ngoài vùng công thức dùng chung khai báo trong file."
                ));
            }
        }
    }
    if raw.cell.has_formula && (!raw.cell.has_cached_value || stale_workbook) {
        raw.cell.stale_cache = true;
    }
    Ok(raw.cell)
}

/// Đọc thẻ `<f ...>công thức</f>` trong thân ô: trả công thức nguyên
/// văn (đã giải thực thể XML), loại t, mã si của shared formula và
/// vùng ref của shared/array formula.
fn parse_formula_element(body: &str) -> (String, String, Option<String>, Option<String>) {
    let Some(at) = find_tag(body, "<f") else {
        return (String::new(), String::new(), None, None);
    };
    let tail = &body[at..];
    let Some(tag_end) = tail.find('>') else {
        return (String::new(), String::new(), None, None);
    };
    let tag = &tail[..tag_end];
    let formula_type = attr_value(tag, &["t"]).unwrap_or_default();
    let shared_id = attr_value(tag, &["si"]);
    let formula_ref = attr_value(tag, &["ref"]);
    if tag.ends_with('/') {
        return (String::new(), formula_type, shared_id, formula_ref);
    }
    let Some(end) = tail.find("</f>") else {
        return (String::new(), formula_type, shared_id, formula_ref);
    };
    let formula = xml_unescape(tail[tag_end + 1..end].trim());
    (formula, formula_type, shared_id, formula_ref)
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

/// Công thức ODF dạng `of:=SUM([.A2:.B2])`, `oooc:=SUM(A2:B2)` hoặc
/// `msoxl:=...` -> dạng Excel `SUM(A2:B2)` để so khớp như xlsx.
fn normalize_odf_formula(raw: &str) -> String {
    let body = match raw.find(":=") {
        Some(at) => &raw[at + 2..],
        None => raw.trim().trim_start_matches('='),
    };
    let mut out = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut in_string = false;
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            out.push(c);
            if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '[' | ']' => {}
            ';' => out.push(','),
            '.' => {
                // [.A1] -> A1; [Sheet1.A1] -> Sheet1!A1; số thập phân
                // 1.5 giữ nguyên.
                let prev = out.chars().last();
                let next = chars.get(i + 1).copied();
                if prev.is_some_and(|p| p.is_ascii_alphanumeric() || p == '_')
                    && next.is_some_and(|n| n.is_ascii_alphabetic() || n == '$')
                {
                    out.push('!');
                } else if prev.is_some_and(|p| p.is_ascii_digit())
                    && next.is_some_and(|n| n.is_ascii_digit())
                {
                    out.push('.');
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Kiểu số ODF (number:*-style) -> mã định dạng kiểu Excel để dùng
/// chung logic so khớp tiền tệ/phần trăm/ngày. Trả về ánh xạ
/// tên kiểu số -> mã định dạng, và tên kiểu ô -> tên kiểu số.
fn odf_format_maps(zip: &ZipEntries) -> (HashMap<String, String>, HashMap<String, String>) {
    let mut number_styles: HashMap<String, String> = HashMap::new();
    let mut cell_styles: HashMap<String, String> = HashMap::new();
    let mut parents: HashMap<String, String> = HashMap::new();
    for part in ["content.xml", "styles.xml"] {
        let Some(xml) = zip.text(part) else { continue };
        // Kiểu ô: style:style family="table-cell" data-style-name=...
        let mut rest = xml.as_str();
        while let Some(at) = find_tag(rest, "<style:style") {
            let tail = &rest[at..];
            let Some(tag_end) = tail.find('>') else { break };
            let tag = &tail[..tag_end];
            if let Some(name) = attr_value(tag, &["style:name"]) {
                if let Some(data_style) = attr_value(tag, &["style:data-style-name"]) {
                    cell_styles.insert(name.clone(), data_style);
                }
                if let Some(parent) = attr_value(tag, &["style:parent-style-name"]) {
                    parents.insert(name, parent);
                }
            }
            rest = &tail[tag_end + 1..];
        }
        // Kiểu số: number:number-style / currency / percentage / date...
        for (tag_name, kind) in [
            ("<number:number-style", "number"),
            ("<number:currency-style", "currency"),
            ("<number:percentage-style", "percentage"),
            ("<number:date-style", "date"),
            ("<number:time-style", "time"),
        ] {
            let mut rest = xml.as_str();
            while let Some(at) = find_tag(rest, tag_name) {
                let tail = &rest[at..];
                let Some(tag_end) = tail.find('>') else { break };
                let tag = &tail[..tag_end];
                let close = format!("</{}>", &tag_name[1..]);
                let end = tail.find(&close).unwrap_or(tail.len());
                let block = &tail[..end];
                if let Some(name) = attr_value(tag, &["style:name"]) {
                    number_styles
                        .entry(name)
                        .or_insert_with(|| odf_number_style_code(kind, tag, block));
                }
                rest = &tail[end..];
            }
        }
    }
    // Kiểu ô kế thừa kiểu số từ kiểu cha (thường ở styles.xml).
    for (name, parent) in &parents {
        if !cell_styles.contains_key(name) {
            let mut current = parent.clone();
            for _ in 0..8 {
                if let Some(data_style) = cell_styles.get(&current) {
                    cell_styles.insert(name.clone(), data_style.clone());
                    break;
                }
                match parents.get(&current) {
                    Some(next) => current = next.clone(),
                    None => break,
                }
            }
        }
    }
    (number_styles, cell_styles)
}

fn odf_number_style_code(kind: &str, style_tag: &str, block: &str) -> String {
    // Phần số: number:number number:decimal-places / number:grouping.
    let mut decimals = 0usize;
    let mut grouping = false;
    if let Some(at) = find_tag(block, "<number:number") {
        let tail = &block[at..];
        if let Some(tag_end) = tail.find('>') {
            let tag = &tail[..tag_end];
            decimals = attr_value(tag, &["number:decimal-places"])
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            grouping = attr_value(tag, &["number:grouping"]).as_deref() == Some("true");
        }
    }
    let number_part = format!(
        "{}{}",
        if grouping { "#,##0" } else { "0" },
        if decimals > 0 {
            format!(".{}", "0".repeat(decimals))
        } else {
            String::new()
        }
    );
    match kind {
        "percentage" => format!("{number_part}%"),
        "currency" => {
            // Ký hiệu ở number:currency-symbol hoặc style:currency.
            let mut symbol = String::new();
            if let Some(at) = find_tag(block, "<number:currency-symbol") {
                let tail = &block[at..];
                if let Some(end) = tail.find("</number:currency-symbol>") {
                    symbol = xml_text(&tail[..end]).trim().to_string();
                }
            }
            if symbol.is_empty() {
                symbol = match attr_value(style_tag, &["style:currency"]).as_deref() {
                    Some("VND") => "₫".into(),
                    Some("USD") => "$".into(),
                    Some("EUR") => "€".into(),
                    Some(other) => other.to_string(),
                    None => "₫".into(),
                };
            }
            format!("{number_part} {symbol}")
        }
        "date" | "time" => {
            // Ghép các thành phần theo đúng thứ tự xuất hiện.
            let mut parts: Vec<&str> = Vec::new();
            let mut rest = block;
            loop {
                let candidates = [
                    ("<number:day", "dd"),
                    ("<number:month", "mm"),
                    ("<number:year", "yyyy"),
                    ("<number:hours", "hh"),
                    ("<number:minutes", "mm"),
                    ("<number:seconds", "ss"),
                ];
                let mut best: Option<(usize, &str, &str)> = None;
                for (tag, code) in candidates {
                    if let Some(at) = find_tag(rest, tag) {
                        if best.is_none_or(|(b, _, _)| at < b) {
                            best = Some((at, tag, code));
                        }
                    }
                }
                let Some((at, tag, code)) = best else { break };
                parts.push(code);
                rest = &rest[at + tag.len()..];
            }
            if parts.is_empty() {
                if kind == "date" {
                    "dd/mm/yyyy".into()
                } else {
                    "hh:mm:ss".into()
                }
            } else {
                parts.join(if kind == "date" { "/" } else { ":" })
            }
        }
        _ => number_part,
    }
}

fn odf_cell(
    zip: &ZipEntries,
    content: &str,
    sheet_name: &str,
    cell_ref: &str,
) -> Result<ExcelCell, String> {
    let (want_col, want_row) =
        parse_cell_ref(cell_ref).ok_or_else(|| format!("Ô '{cell_ref}' không hợp lệ."))?;
    let wanted = cell_ref_of(want_col, want_row);
    let (number_styles, cell_styles) = odf_format_maps(zip);
    // Tìm đúng bảng theo tên.
    let mut rest = content;
    let mut table_xml = None;
    while let Some(at) = find_tag(rest, "<table:table") {
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let name = attr_value(&tail[..tag_end], &["table:name", "name"]).unwrap_or_default();
        let end = if tail[..tag_end].ends_with('/') {
            tag_end + 1
        } else {
            tail.find("</table:table>").unwrap_or(tail.len())
        };
        if fold_text(&name) == fold_text(sheet_name) {
            table_xml = Some(&tail[..end]);
            break;
        }
        rest = &tail[end..];
    }
    let table = table_xml.ok_or_else(|| format!("Không có trang tính '{sheet_name}'."))?;

    // Vùng gộp dọc từ các hàng trước: (cột đầu, cột cuối, hàng cuối, ô chủ).
    let mut active_spans: Vec<(usize, usize, usize, String, ExcelCell)> = Vec::new();
    let mut current_row = 0usize;
    let mut rest = table;
    while let Some(at) = find_tag(rest, "<table:table-row") {
        let tail = &rest[at..];
        let Some(tag_end) = tail.find('>') else { break };
        let repeat = attr_value(&tail[..tag_end], &["table:number-rows-repeated"])
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 1_048_576);
        let end = tail.find("</table:table-row>").unwrap_or(tail.len());
        let row_xml = &tail[..end];
        let row_is_wanted = want_row >= current_row && want_row < current_row + repeat;
        // Quét ô trong hàng, tính cả ô lặp, ô bị che (covered) và ô
        // gộp ngang/dọc (spanned).
        let mut current_col = 0usize;
        let mut cells = row_xml;
        loop {
            let normal = find_tag(cells, "<table:table-cell");
            let covered = find_tag(cells, "<table:covered-table-cell");
            let (cat, is_covered) = match (normal, covered) {
                (Some(n), Some(c)) if c < n => (c, true),
                (Some(n), _) => (n, false),
                (None, Some(c)) => (c, true),
                (None, None) => break,
            };
            let ctail = &cells[cat..];
            let Some(ctag_end) = ctail.find('>') else {
                break;
            };
            let ctag = &ctail[..ctag_end];
            let crepeat = attr_value(ctag, &["table:number-columns-repeated"])
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 16_384);
            let cols_spanned = attr_value(ctag, &["table:number-columns-spanned"])
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 16_384);
            let rows_spanned = attr_value(ctag, &["table:number-rows-spanned"])
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 1_048_576);
            let self_closing = ctag.ends_with('/');
            let close_tag = if is_covered {
                "</table:covered-table-cell>"
            } else {
                "</table:table-cell>"
            };
            let cend = if self_closing {
                ctag_end + 1
            } else {
                ctail
                    .find(close_tag)
                    .map(|e| e + close_tag.len())
                    .unwrap_or(ctail.len())
            };
            let cell_xml = &ctail[..cend];
            let col_start = current_col;
            let col_end = current_col + crepeat.max(cols_spanned) - 1;
            if !is_covered {
                let build = |master_ref: &str| -> ExcelCell {
                    let formula = attr_value(ctag, &["table:formula"])
                        .map(|f| normalize_odf_formula(&f))
                        .unwrap_or_default();
                    let value_type = attr_value(ctag, &["office:value-type"]).unwrap_or_default();
                    let cached = attr_value(ctag, &["office:value"])
                        .or_else(|| attr_value(ctag, &["office:date-value"]))
                        .or_else(|| attr_value(ctag, &["office:time-value"]))
                        .or_else(|| attr_value(ctag, &["office:boolean-value"]))
                        .or_else(|| attr_value(ctag, &["office:string-value"]));
                    let text = xml_text(cell_xml)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let value = match &cached {
                        Some(v) if value_type == "boolean" => {
                            if v == "true" {
                                "TRUE".into()
                            } else {
                                "FALSE".into()
                            }
                        }
                        Some(v) => v.clone(),
                        None => text.clone(),
                    };
                    let style_name = attr_value(ctag, &["table:style-name"]).unwrap_or_default();
                    let mut format = cell_styles
                        .get(&style_name)
                        .and_then(|data_style| number_styles.get(data_style))
                        .cloned()
                        .unwrap_or_default();
                    if format.is_empty() {
                        format = match value_type.as_str() {
                            "percentage" => "0%".into(),
                            "currency" => match attr_value(ctag, &["office:currency"]).as_deref() {
                                Some("USD") => "#,##0 $".into(),
                                Some("EUR") => "#,##0 €".into(),
                                _ => "#,##0 ₫".into(),
                            },
                            "date" => "dd/mm/yyyy".into(),
                            "time" => "hh:mm:ss".into(),
                            _ => "General".into(),
                        };
                    }
                    ExcelCell {
                        value,
                        has_formula: !formula.is_empty(),
                        has_cached_value: cached.is_some() || !text.is_empty(),
                        stale_cache: !formula.is_empty() && cached.is_none() && text.is_empty(),
                        formula,
                        format,
                        note: if master_ref != wanted {
                            format!("ô {wanted} thuộc vùng gộp, giá trị nằm ở ô {master_ref}")
                        } else {
                            String::new()
                        },
                        ..Default::default()
                    }
                };
                if row_is_wanted && want_col >= col_start && want_col <= col_end {
                    return Ok(build(&cell_ref_of(col_start, current_row)));
                }
                if rows_spanned > 1 && current_row + rows_spanned > want_row {
                    active_spans.push((
                        col_start,
                        col_end,
                        current_row + rows_spanned - 1,
                        cell_ref_of(col_start, current_row),
                        build(&cell_ref_of(col_start, current_row)),
                    ));
                }
            }
            current_col += crepeat.max(cols_spanned);
            cells = &ctail[cend..];
        }
        if row_is_wanted {
            // Ô đích bị che bởi vùng gộp dọc bắt đầu ở hàng trên.
            for (c1, c2, r2, master_ref, master) in &active_spans {
                if want_col >= *c1 && want_col <= *c2 && want_row <= *r2 {
                    let mut cell = master.clone();
                    if *master_ref != wanted {
                        cell.note =
                            format!("ô {wanted} thuộc vùng gộp, giá trị nằm ở ô {master_ref}");
                    }
                    return Ok(cell);
                }
            }
            return Ok(ExcelCell {
                format: "General".into(),
                ..Default::default()
            });
        }
        current_row += repeat;
        if current_row > want_row {
            break;
        }
        rest = &tail[end..];
    }
    Ok(ExcelCell {
        format: "General".into(),
        ..Default::default()
    })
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

/// Đọc số giáo viên nhập hoặc giá trị ô: chấp nhận thập phân phẩy
/// (8,5), ngăn nghìn nhiều nhóm (1.000.000 / 1,000,000), ký hiệu tiền
/// và dấu phần trăm ở cuối. Một nhóm ngăn duy nhất như 1.000/1,000
/// giữ nghĩa thập phân để không biến 1,000 thành 1000. Giá trị thô
/// trong xlsx/ods luôn là số bất biến nên không bị ảnh hưởng.
fn parse_number(raw: &str) -> Option<f64> {
    let mut cleaned = raw.trim().to_lowercase();
    for token in ["vnđ", "vnd", "đồng", "₫", "$", "€", "£", "¥", "%"] {
        cleaned = cleaned.replace(token, "");
    }
    let cleaned = cleaned.replace([' ', '\u{a0}'], "");
    if cleaned.is_empty() {
        return None;
    }
    let has_dot = cleaned.contains('.');
    let has_comma = cleaned.contains(',');
    let normalized = if has_dot && has_comma {
        // Dấu xuất hiện sau cùng là dấu thập phân.
        if cleaned.rfind(',') > cleaned.rfind('.') {
            cleaned.replace('.', "").replace(',', ".")
        } else {
            cleaned.replace(',', "")
        }
    } else if has_comma {
        if cleaned.matches(',').count() > 1 {
            cleaned.replace(',', "")
        } else {
            cleaned.replace(',', ".")
        }
    } else if has_dot && cleaned.matches('.').count() > 1 {
        cleaned.replace('.', "")
    } else {
        cleaned
    };
    normalized.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn numbers_close(a: f64, e: f64) -> bool {
    (a - e).abs() <= 0.000_001_f64.max(e.abs() * 0.000_001)
}

/// Ngày dạng dd/mm/yyyy, dd-mm-yyyy (kiểu Việt Nam) hoặc yyyy-mm-dd
/// (ODS/ISO) -> (năm, tháng, ngày) đã kiểm tra ngày thật.
fn parse_date_value(raw: &str) -> Option<(i64, u32, u32)> {
    let raw = raw.trim().split(['T', ' ']).next()?;
    let parts: Vec<&str> = raw.split(['/', '-']).collect();
    if parts.len() != 3 {
        return None;
    }
    let nums: Option<Vec<i64>> = parts.iter().map(|p| p.trim().parse().ok()).collect();
    let nums = nums?;
    let (year, month, day) = if parts[0].len() == 4 {
        (nums[0], nums[1], nums[2])
    } else {
        (nums[2], nums[1], nums[0])
    };
    if !(1900..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > days_in_month {
        return None;
    }
    Some((year, month as u32, day as u32))
}

/// Số serial ngày Excel (gốc 1899-12-30, gồm lỗi năm nhuận 1900 của
/// Excel với serial >= 61) -> (năm, tháng, ngày).
fn excel_serial_to_date(serial: f64) -> Option<(i64, u32, u32)> {
    if !(1.0..=2_958_465.0).contains(&serial) {
        return None;
    }
    // Thuật toán civil-from-days (Howard Hinnant), gốc 1899-12-30 là
    // ngày -25569 so với 1970-01-01.
    let days = serial.floor() as i64 - 25_569;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    Some((year, month as u32, day as u32))
}

#[cfg(test)]
fn values_equal(actual: &str, expected: &str) -> bool {
    values_equal_formatted(actual, "", expected)
}

/// So giá trị ô với yêu cầu có xét định dạng: ô ngày lưu serial/ISO
/// khớp ngày giáo viên nhập; ô phần trăm lưu 0.85 khớp "85%", "85"
/// (giá trị hiển thị) và "0.85"; ô tiền khớp số kèm ký hiệu tiền.
fn values_equal_formatted(actual: &str, format: &str, expected: &str) -> bool {
    if let (Some(a), Some(e)) = (parse_date_value(actual), parse_date_value(expected)) {
        return a == e;
    }
    let features = format_features(&normalize_format_code(format));
    if features.date {
        if let (Some(serial), Some(want)) = (parse_number(actual), parse_date_value(expected)) {
            if let Some(date) = excel_serial_to_date(serial) {
                return date == want;
            }
        }
    }
    if let (Some(a), Some(e)) = (parse_number(actual), parse_number(expected)) {
        if numbers_close(a, e) {
            return true;
        }
        // Yêu cầu ghi kèm %: 85% nghĩa là 0.85 trong ô.
        if expected.contains('%') && numbers_close(a, e / 100.0) {
            return true;
        }
        // Ô định dạng phần trăm hiển thị 85% trong khi lưu 0.85: giáo
        // viên nhập 85 cũng là giá trị hiển thị đúng.
        if features.percent && numbers_close(a * 100.0, e) {
            return true;
        }
        return false;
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
        let (status, detail) = evaluate_check(check, files, &mut zip_cache);
        // Chỉ mục đạt chắc chắn mới cộng điểm gợi ý; chưa đạt và không
        // kết luận được đều 0 gợi ý nhưng trạng thái phân biệt rõ để
        // giáo viên quyết định điểm cuối, nhất là mục không kết luận.
        let points = if status == PracticalCheckStatus::Passed {
            check.points_milli
        } else {
            0
        };
        if status == PracticalCheckStatus::Inconclusive {
            evaluation.inconclusive_checks += 1;
        }
        *by_criterion.entry(check.criterion_id.clone()).or_default() += points;
        evaluation.results.push(PracticalCheckResult {
            check_id: check.id.clone(),
            criterion_id: check.criterion_id.clone(),
            label: check.label.clone(),
            passed: status == PracticalCheckStatus::Passed,
            status,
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
) -> (PracticalCheckStatus, String) {
    use PracticalCheckStatus::{Failed, Passed};
    fn verdict(passed: bool, detail: String) -> (PracticalCheckStatus, String) {
        if passed {
            (PracticalCheckStatus::Passed, detail)
        } else {
            (PracticalCheckStatus::Failed, detail)
        }
    }
    fn inconclusive(reason: String) -> (PracticalCheckStatus, String) {
        (
            PracticalCheckStatus::Inconclusive,
            format!(
                "Không kết luận được: {reason} Giáo viên mở file chấm tay; điểm tự động chỉ là gợi ý, không phải điểm cuối."
            ),
        )
    }
    let Some(file) = find_file(files, &check.relative_path) else {
        return (Failed, format!("Chưa có file '{}'.", check.relative_path));
    };
    if check.kind == "file_exists" {
        return verdict(
            !file.data.is_empty(),
            if file.data.is_empty() {
                format!("File '{}' trống.", check.relative_path)
            } else {
                format!(
                    "Đã có file '{}' ({} bytes).",
                    check.relative_path,
                    file.data.len()
                )
            },
        );
    }
    if check.kind == "file_min_bytes" {
        let min = check.expected.trim().parse::<u64>().unwrap_or(1);
        return verdict(
            file.data.len() as u64 >= min,
            format!(
                "File có {} bytes, yêu cầu ít nhất {min} bytes.",
                file.data.len()
            ),
        );
    }
    if file.data.len() as u64 > MAX_PRACTICAL_FILE_BYTES {
        return inconclusive(format!(
            "File '{}' quá lớn ({} bytes) để kiểm tra tự động chắc chắn.",
            check.relative_path,
            file.data.len()
        ));
    }
    if check.kind == "text_contains" {
        if file.data.starts_with(b"PK\x03\x04") {
            return inconclusive(
                "File là gói nén Office/Scratch, kiểm tra chứa chữ trên dữ liệu thô không chắc chắn."
                    .into(),
            );
        }
        let text = String::from_utf8_lossy(&file.data);
        let passed = normalized_contains(&text, &check.expected);
        return verdict(
            passed,
            if passed {
                format!("File chứa '{}'.", check.expected)
            } else {
                format!("File chưa chứa '{}'.", check.expected)
            },
        );
    }
    if !is_known_check_kind(&check.kind) {
        return inconclusive(format!(
            "Loại kiểm tra '{}' chưa hỗ trợ, cần giáo viên xem lại cấu hình.",
            check.kind
        ));
    }
    let key = file.relative_path.to_ascii_lowercase();
    let zip = zip_cache
        .entry(key)
        .or_insert_with(|| unzip_limited(&file.data));
    let zip = match zip {
        Ok(zip) => zip,
        Err(e) => return inconclusive(format!("Không đọc chắc chắn được file: {e}")),
    };
    if let Err(e) = validate_package_for_check(zip, &check.relative_path, &check.kind) {
        return inconclusive(e);
    }
    // Kiểm tra trên một ô Excel/ODS dùng chung cách phân loại trạng thái.
    let cell_check = |zip: &ZipEntries| -> Result<ExcelCell, (PracticalCheckStatus, String)> {
        match excel_cell(zip, &check.sheet, &check.cell) {
            Ok(cell) => {
                if let Some(reason) = &cell.inconclusive {
                    return Err(inconclusive(reason.clone()));
                }
                if cell.sheet_hidden {
                    return Err(inconclusive(format!(
                        "Trang tính '{}' đang ẩn nên không tính đạt/chưa đạt tự động (ô {}: giá trị '{}', công thức '{}', định dạng '{}').",
                        check.sheet, check.cell, cell.value, cell.formula, cell.format
                    )));
                }
                Ok(cell)
            }
            Err(e) if e.starts_with("Không có trang tính") => Err((Failed, e)),
            Err(e) => Err(inconclusive(e)),
        }
    };
    match check.kind.as_str() {
        "sheet_exists" => match excel_sheets(zip) {
            Ok(sheets) => {
                let found = sheets
                    .iter()
                    .find(|sheet| fold_text(&sheet.name) == fold_text(&check.sheet));
                let listing = sheets
                    .iter()
                    .map(|sheet| {
                        if sheet.hidden {
                            format!("{} (ẩn)", sheet.name)
                        } else {
                            sheet.name.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                match found {
                    Some(sheet) if sheet.hidden => inconclusive(format!(
                        "Trang tính '{}' có nhưng đang ẩn. Trang tính hiện có: {listing}.",
                        check.sheet
                    )),
                    Some(_) => (
                        Passed,
                        format!(
                            "Có trang tính '{}'. Trang tính hiện có: {listing}.",
                            check.sheet
                        ),
                    ),
                    None => (
                        Failed,
                        format!(
                            "Không có trang tính '{}'. Trang tính hiện có: {listing}.",
                            check.sheet
                        ),
                    ),
                }
            }
            Err(e) => inconclusive(e),
        },
        "cell_value" => match cell_check(zip) {
            Ok(cell) => {
                if cell.stale_cache {
                    return inconclusive(format!(
                        "Ô {}!{} có công thức '{}' nhưng giá trị cache '{}' có thể cũ (file yêu cầu tính lại khi mở, tính thủ công hoặc chưa có cache), yêu cầu '{}'.",
                        check.sheet, check.cell, cell.formula, cell.value, check.expected
                    ));
                }
                let note = if cell.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", cell.note)
                };
                verdict(
                    values_equal_formatted(&cell.value, &cell.format, &check.expected),
                    format!(
                        "Ô {}!{} = '{}' (định dạng '{}'), yêu cầu '{}'.{note}",
                        check.sheet, check.cell, cell.value, cell.format, check.expected
                    ),
                )
            }
            Err(result) => result,
        },
        "cell_formula_contains" => match cell_check(zip) {
            Ok(cell) => {
                let note = if cell.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", cell.note)
                };
                verdict(
                    formula_contains(&cell.formula, &check.expected),
                    format!(
                        "Công thức ô {}!{}: '{}', yêu cầu chứa '{}'.{note}",
                        check.sheet, check.cell, cell.formula, check.expected
                    ),
                )
            }
            Err(result) => result,
        },
        "cell_format_contains" => match cell_check(zip) {
            Ok(cell) => {
                let note = if cell.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", cell.note)
                };
                verdict(
                    format_contains(&cell.format, &check.expected),
                    format!(
                        "Định dạng ô {}!{}: '{}', yêu cầu chứa '{}'.{note}",
                        check.sheet, check.cell, cell.format, check.expected
                    ),
                )
            }
            Err(result) => result,
        },
        "doc_contains" => {
            let Some(text) = document_text(zip) else {
                return inconclusive("Không đọc được nội dung văn bản chính.".into());
            };
            let passed = normalized_contains(&text, &check.expected);
            verdict(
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
            verdict(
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
                    let mut odf_tables = 0usize;
                    let mut rest = xml.as_str();
                    while let Some(at) = find_tag(rest, "<table:table") {
                        odf_tables += 1;
                        rest = &rest[at + 12..];
                    }
                    top + odf_tables
                }
                "doc_image_count" => {
                    // Đếm ảnh nhúng một lần: ưu tiên media thật, nếu
                    // không có media mới đếm blip/draw:image.
                    let media = zip.has_prefix("word/media/") + zip.has_prefix("pictures/");
                    if media > 0 {
                        media
                    } else {
                        count_occurrences(&xml, "<a:blip") + count_occurrences(&xml, "<draw:image")
                    }
                }
                _ => {
                    // Số danh sách riêng theo numId; nếu không đọc được
                    // numId mới đếm đoạn có numPr/danh sách ODF.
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
            verdict(
                count >= min,
                format!("Đếm được {count}, yêu cầu ít nhất {min}."),
            )
        }
        "ppt_slide_count" | "ppt_contains" => {
            // PowerPoint: ppt/slides/slide*.xml. LibreOffice Impress
            // (ODP): draw:page trong content.xml.
            let mut slide_texts: Vec<String> = Vec::new();
            if package_kind(zip) == PackageKind::PowerPoint {
                for name in &zip.names {
                    let low = name.to_ascii_lowercase();
                    if low.starts_with("ppt/slides/slide") && low.ends_with(".xml") {
                        if let Some(xml) = zip.text(name) {
                            if xml_root_ok(&xml, &["p:sld"]) {
                                slide_texts.push(xml_text(&xml));
                            }
                        }
                    }
                }
                if slide_texts.is_empty() {
                    return inconclusive(
                        "Bài trình chiếu thiếu trang ppt/slides/slide*.xml hợp lệ.".into(),
                    );
                }
            } else {
                let content = zip.text("content.xml").unwrap_or_default();
                let mut rest = content.as_str();
                while let Some(at) = find_tag(rest, "<draw:page") {
                    let tail = &rest[at..];
                    let tag_end = tail.find('>').unwrap_or(tail.len());
                    let end = if tail[..tag_end].ends_with('/') {
                        tag_end + 1
                    } else {
                        tail.find("</draw:page>").unwrap_or(tail.len())
                    };
                    slide_texts.push(xml_text(&tail[..end]));
                    rest = &tail[end..];
                }
                if slide_texts.is_empty() {
                    return inconclusive(
                        "File ODF không có trang trình chiếu draw:page, có thể không phải bài Impress."
                            .into(),
                    );
                }
            }
            if check.kind == "ppt_slide_count" {
                let min = check.expected.trim().parse::<usize>().unwrap_or(1);
                verdict(
                    slide_texts.len() >= min,
                    format!(
                        "Bài trình chiếu có {} trang, yêu cầu ít nhất {min}.",
                        slide_texts.len()
                    ),
                )
            } else {
                let passed = normalized_contains(&slide_texts.join(" "), &check.expected);
                verdict(
                    passed,
                    if passed {
                        format!("Bài trình chiếu chứa '{}'.", check.expected)
                    } else {
                        format!("Bài trình chiếu chưa chứa '{}'.", check.expected)
                    },
                )
            }
        }
        "scratch_contains" => {
            let project = zip.text("project.json").unwrap_or_default();
            let passed = scratch_contains(&project, &check.expected);
            verdict(
                passed,
                if passed {
                    format!("Dự án Scratch chứa '{}'.", check.expected)
                } else {
                    format!("Dự án Scratch chưa chứa '{}'.", check.expected)
                },
            )
        }
        _ => inconclusive(format!("Loại kiểm tra chưa hỗ trợ: {}", check.kind)),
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

    #[test]
    fn xlsx_shared_and_inline_strings_strip_phonetic_rph() {
        let workbook = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Phieu cham" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
        let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let shared = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><r><t>HS01</t></r><rPh sb="0" eb="4"><t>PHIENAM</t></rPh><phoneticPr fontId="1"/></si></sst>"#;
        let sheet = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><r><t>HS02</t></r><x:rPh sb="0" eb="4"><t>PHIENAM2</t></x:rPh></is></c></row></sheetData></worksheet>"#;
        let xlsx = zip_stored(&[
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
            ("xl/sharedStrings.xml", shared.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ]);
        let rows = read_xlsx_first_sheet_rows(&xlsx).unwrap();
        assert_eq!(rows[0][0], "HS01");
        assert_eq!(rows[0][1], "HS02");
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

    fn single_check(
        kind: &str,
        path: &str,
        sheet: &str,
        cell: &str,
        expected: &str,
        data: Vec<u8>,
    ) -> PracticalCheckResult {
        let cfg = PracticalConfig {
            enabled: true,
            practical_points_milli: 1000,
            required_files: vec![RequiredFile {
                relative_path: path.into(),
                min_bytes: 1,
            }],
            criteria: vec![PracticalCriterion {
                id: "c1".into(),
                label: "Tiêu chí".into(),
                max_milli: 1000,
            }],
            checks: vec![PracticalCheck {
                id: "k1".into(),
                criterion_id: "c1".into(),
                label: "Kiểm tra".into(),
                kind: kind.into(),
                relative_path: path.into(),
                sheet: sheet.into(),
                cell: cell.into(),
                expected: expected.into(),
                points_milli: 1000,
            }],
            ..Default::default()
        };
        let evaluation = evaluate_practical(
            &cfg,
            &[PracticalFileData {
                relative_path: path.into(),
                data,
            }],
        );
        assert_eq!(evaluation.results.len(), 1);
        evaluation.results.into_iter().next().unwrap()
    }

    fn xlsx(sheet_xml: &str) -> Vec<u8> {
        xlsx_full("", "", sheet_xml, "")
    }

    fn xlsx_full(
        workbook_extra: &str,
        sheet_state: &str,
        sheet_xml: &str,
        styles_xml: &str,
    ) -> Vec<u8> {
        let workbook = format!(
            "<workbook xmlns:r=\"x\">{workbook_extra}<sheets><sheet name=\"Diem\" sheetId=\"1\" state=\"{sheet_state}\" r:id=\"rId1\"/></sheets></workbook>"
        );
        let sheet = format!("<worksheet><sheetData>{sheet_xml}</sheetData></worksheet>");
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("xl/workbook.xml", workbook.as_bytes()),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ];
        if !styles_xml.is_empty() {
            entries.push(("xl/styles.xml", styles_xml.as_bytes()));
        }
        // workbook/sheet sống tới hết hàm nên mượn được.
        zip_stored(&entries)
    }

    #[test]
    fn shared_formula_fill_down_translates_relative_refs() {
        // Fill C2:C4 từ A2+B2; $D$1 giữ nguyên, A dịch hàng.
        let data = xlsx(
            "<row r=\"2\"><c r=\"A2\"><v>1</v></c><c r=\"B2\"><v>2</v></c><c r=\"C2\"><f t=\"shared\" ref=\"C2:C4\" si=\"0\">A2+B2+$D$1</f><v>3</v></c></row>\
             <row r=\"3\"><c r=\"A3\"><v>4</v></c><c r=\"B3\"><v>5</v></c><c r=\"C3\"><f t=\"shared\" si=\"0\"/><v>9</v></c></row>\
             <row r=\"4\"><c r=\"C4\"><f t=\"shared\" si=\"0\"/><v>0</v></c></row>",
        );
        let result = single_check(
            "cell_formula_contains",
            "Bang.xlsx",
            "Diem",
            "C3",
            "A3+B3",
            data.clone(),
        );
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
        // Công thức ô chủ không được tính cho ô fill xuống.
        let result = single_check(
            "cell_formula_contains",
            "Bang.xlsx",
            "Diem",
            "C3",
            "A2+B2",
            data,
        );
        assert_eq!(result.status, PracticalCheckStatus::Failed, "{result:?}");
        assert_eq!(
            translate_formula("$A2+A$2+LOG10(A1)", 1, 1),
            "$A3+B$2+LOG10(B2)"
        );
        // Công thức mảng: ô trong vùng nhưng không phải ô chủ vẫn
        // nhận công thức của cả vùng.
        let data = xlsx(
            "<row r=\"2\"><c r=\"C2\"><f t=\"array\" ref=\"C2:C3\">SUM(A2:B3)</f><v>10</v></c></row>\
             <row r=\"3\"><c r=\"C3\"><v>10</v></c></row>",
        );
        let result = single_check(
            "cell_formula_contains",
            "Bang.xlsx",
            "Diem",
            "C3",
            "SUM",
            data,
        );
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
    }

    #[test]
    fn stale_or_missing_cached_value_is_inconclusive_not_failed() {
        // fullCalcOnLoad: cache 0 nhưng công thức có thể cho 8.5 khi mở.
        let data = xlsx_full(
            "<calcPr fullCalcOnLoad=\"1\"/>",
            "visible",
            "<row r=\"2\"><c r=\"C2\"><f>AVERAGE(A2:B2)</f><v>0</v></c></row>",
            "",
        );
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C2", "8,5", data);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        assert!(!result.passed && result.points_milli == 0);
        assert!(result.detail.contains("Không kết luận được"));
        // Công thức không có cache (file do chương trình tạo).
        let data = xlsx("<row r=\"2\"><c r=\"C2\"><f>AVERAGE(A2:B2)</f></c></row>");
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C2", "8,5", data);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Cache bình thường, sai thật: chưa đạt.
        let data = xlsx("<row r=\"2\"><c r=\"C2\"><f>AVERAGE(A2:B2)</f><v>7</v></c></row>");
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C2", "8,5", data);
        assert_eq!(result.status, PracticalCheckStatus::Failed, "{result:?}");
    }

    #[test]
    fn hidden_sheet_and_merged_cells() {
        let hidden = xlsx_full(
            "",
            "hidden",
            "<row r=\"2\"><c r=\"C2\"><v>8.5</v></c></row>",
            "",
        );
        let result = single_check("sheet_exists", "Bang.xlsx", "Diem", "", "", hidden.clone());
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C2", "8,5", hidden);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Ô gộp A1:C1: kiểm tra B1/C1 đọc giá trị ở A1.
        let merged = zip_stored(&[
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
                br#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Bang diem</t></is></c><c r="B1"/><c r="C1"/></row></sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells></worksheet>"#,
            ),
        ]);
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C1", "Bang diem", merged);
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
        assert!(result.detail.contains("vùng gộp"), "{result:?}");
    }

    #[test]
    fn currency_percent_date_formats_and_values() {
        let styles = "<styleSheet><numFmts count=\"2\">\
            <numFmt numFmtId=\"164\" formatCode=\"#,##0 &quot;₫&quot;\"/>\
            <numFmt numFmtId=\"165\" formatCode=\"dd/mm/yyyy\"/></numFmts>\
            <cellXfs count=\"4\"><xf numFmtId=\"0\"/><xf numFmtId=\"164\"/>\
            <xf numFmtId=\"10\"/><xf numFmtId=\"165\"/></cellXfs></styleSheet>";
        let data = xlsx_full(
            "",
            "visible",
            "<row r=\"2\"><c r=\"A2\" s=\"1\"><v>1500000</v></c>\
             <c r=\"B2\" s=\"2\"><v>0.85</v></c><c r=\"C2\" s=\"3\"><v>45658</v></c></row>",
            styles,
        );
        for (cell, expected) in [
            ("A2", "tiền tệ"),
            ("A2", "#,##0 ₫"),
            ("B2", "0.00%"),
            ("B2", "phần trăm"),
            ("C2", "dd/mm/yyyy"),
            ("C2", "ngày"),
        ] {
            let result = single_check(
                "cell_format_contains",
                "Bang.xlsx",
                "Diem",
                cell,
                expected,
                data.clone(),
            );
            assert_eq!(
                result.status,
                PracticalCheckStatus::Passed,
                "{cell} {expected}: {result:?}"
            );
        }
        // Sai ký hiệu tiền / sai số thập phân phần trăm: chưa đạt.
        for (cell, expected) in [("A2", "$"), ("B2", "0%"), ("A2", "0.00%")] {
            let result = single_check(
                "cell_format_contains",
                "Bang.xlsx",
                "Diem",
                cell,
                expected,
                data.clone(),
            );
            assert_eq!(
                result.status,
                PracticalCheckStatus::Failed,
                "{cell} {expected}: {result:?}"
            );
        }
        for (cell, expected) in [
            ("A2", "1.500.000 ₫"),
            ("B2", "85%"),
            ("B2", "85"),
            ("C2", "01/01/2025"),
        ] {
            let result = single_check(
                "cell_value",
                "Bang.xlsx",
                "Diem",
                cell,
                expected,
                data.clone(),
            );
            assert_eq!(
                result.status,
                PracticalCheckStatus::Passed,
                "{cell} {expected}: {result:?}"
            );
        }
        assert!(values_equal("8,5", "8.5"));
        assert!(!values_equal("1,000", "1000"));
    }

    #[test]
    fn ods_libreoffice_cell_formula_format_merged_hidden() {
        let content = "<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
            xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
            xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
            xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" \
            xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">\
            <office:automatic-styles>\
            <number:currency-style style:name=\"N1\"><number:number number:decimal-places=\"0\" number:grouping=\"true\"/><number:currency-symbol>₫</number:currency-symbol></number:currency-style>\
            <number:percentage-style style:name=\"N2\"><number:number number:decimal-places=\"2\"/></number:percentage-style>\
            <style:style style:name=\"ce1\" style:family=\"table-cell\" style:data-style-name=\"N1\"/>\
            <style:style style:name=\"ce2\" style:family=\"table-cell\" style:data-style-name=\"N2\"/>\
            <style:style style:name=\"ta1\" style:family=\"table\"><style:table-properties table:display=\"false\"/></style:style>\
            </office:automatic-styles><office:body><office:spreadsheet>\
            <table:table table:name=\"Diem\">\
            <table:table-row><table:table-cell table:number-columns-spanned=\"2\" office:value-type=\"string\"><text:p>Bang diem</text:p></table:table-cell><table:covered-table-cell/></table:table-row>\
            <table:table-row><table:table-cell office:value-type=\"float\" office:value=\"8\"/><table:table-cell office:value-type=\"float\" office:value=\"9\"/>\
            <table:table-cell table:formula=\"of:=AVERAGE([.A2:.B2])\" office:value-type=\"float\" office:value=\"8.5\"/></table:table-row>\
            <table:table-row><table:table-cell table:style-name=\"ce1\" office:value-type=\"currency\" office:currency=\"VND\" office:value=\"1500000\"/>\
            <table:table-cell table:style-name=\"ce2\" office:value-type=\"percentage\" office:value=\"0.85\"/>\
            <table:table-cell office:value-type=\"date\" office:date-value=\"2025-01-01\"/></table:table-row>\
            </table:table>\
            <table:table table:name=\"An\" table:style-name=\"ta1\"><table:table-row><table:table-cell office:value-type=\"float\" office:value=\"1\"/></table:table-row></table:table>\
            </office:spreadsheet></office:body></office:document-content>";
        let data = zip_stored(&[
            (
                "mimetype",
                b"application/vnd.oasis.opendocument.spreadsheet",
            ),
            ("content.xml", content.as_bytes()),
        ]);
        for (kind, sheet, cell, expected) in [
            ("cell_value", "Diem", "B1", "Bang diem"),
            ("cell_formula_contains", "Diem", "C2", "AVERAGE(A2:B2)"),
            ("cell_value", "Diem", "C2", "8,5"),
            ("cell_format_contains", "Diem", "A3", "tiền tệ"),
            ("cell_format_contains", "Diem", "B3", "0.00%"),
            ("cell_value", "Diem", "C3", "01/01/2025"),
            ("sheet_exists", "Diem", "", ""),
        ] {
            let result = single_check(kind, "Bang.ods", sheet, cell, expected, data.clone());
            assert_eq!(
                result.status,
                PracticalCheckStatus::Passed,
                "{kind} {cell} {expected}: {result:?}"
            );
        }
        let result = single_check("sheet_exists", "Bang.ods", "An", "", "", data);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Gộp dọc ODS: ô bị che ở hàng dưới đọc giá trị ô chủ hàng trên.
        let content = "<office:document-content><office:body><office:spreadsheet>\
            <table:table table:name=\"Diem\">\
            <table:table-row><table:table-cell table:number-rows-spanned=\"2\" office:value-type=\"string\"><text:p>Nhom 1</text:p></table:table-cell></table:table-row>\
            <table:table-row><table:covered-table-cell/></table:table-row>\
            </table:table></office:spreadsheet></office:body></office:document-content>";
        let data = zip_stored(&[("content.xml", content.as_bytes())]);
        let result = single_check("cell_value", "Bang.ods", "Diem", "A2", "Nhom 1", data);
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
    }

    #[test]
    fn fake_packages_crc_and_main_part_are_inconclusive() {
        // ZIP hợp lệ nhưng thiếu part chính Excel.
        let fake = zip_stored(&[("hello.txt", b"Diem 8.5")]);
        let result = single_check("sheet_exists", "Bang.xlsx", "Diem", "", "", fake);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Đổi đuôi: nội dung Word nhưng tên .xlsx.
        let renamed = zip_stored(&[(
            "word/document.xml",
            "<w:document><w:body><w:p><w:r><w:t>Diem</w:t></w:r></w:p></w:body></w:document>"
                .as_bytes(),
        )]);
        let result = single_check("sheet_exists", "Bang.xlsx", "Diem", "", "", renamed);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Part chính là chữ thường chứa sẵn đáp án: không chấm đạt.
        let fake_doc = zip_stored(&[("word/document.xml", b"An toan mang")]);
        let result = single_check("doc_contains", "Bai.docx", "", "", "An toan mang", fake_doc);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Sai CRC: sửa một byte dữ liệu stored sau khi đóng gói.
        let mut corrupted = xlsx("<row r=\"2\"><c r=\"C2\"><v>8.5</v></c></row>");
        let at = corrupted
            .windows(3)
            .position(|w| w == b"8.5")
            .expect("có giá trị trong gói");
        corrupted[at] = b'9';
        let result = single_check("cell_value", "Bang.xlsx", "Diem", "C2", "9.5", corrupted);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        assert!(result.detail.contains("CRC"), "{result:?}");
        // Scratch giả: project.json không phải JSON dự án.
        let fake_scratch = zip_stored(&[("project.json", br#"{"opcode":"motion_movesteps"}"#)]);
        let result = single_check(
            "scratch_contains",
            "Bai.sb3",
            "",
            "",
            "motion_movesteps",
            fake_scratch,
        );
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // PowerPoint thiếu presentation.xml dù có slide chứa đáp án.
        let fake_ppt = zip_stored(&[(
            "ppt/slides/slide1.xml",
            "<p:sld><a:t>Xin chao</a:t></p:sld>".as_bytes(),
        )]);
        let result = single_check("ppt_contains", "Bai.pptx", "", "", "Xin chao", fake_ppt);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
        // Thiếu file thật: chưa đạt, phân biệt với không kết luận được.
        let cfg = config();
        let evaluation = evaluate_practical(&cfg, &[]);
        assert!(evaluation
            .results
            .iter()
            .all(|r| r.status == PracticalCheckStatus::Failed));
        assert_eq!(evaluation.inconclusive_checks, 0);
    }

    #[test]
    fn odp_slides_and_oversize_entry_are_handled() {
        let content = "<office:document-content><office:body><office:presentation>\
            <draw:page><text:p>Xin chào lớp</text:p></draw:page>\
            <draw:page><text:p>Trang hai</text:p></draw:page>\
            </office:presentation></office:body></office:document-content>";
        let data = zip_stored(&[
            (
                "mimetype",
                b"application/vnd.oasis.opendocument.presentation",
            ),
            ("content.xml", content.as_bytes()),
        ]);
        let result = single_check("ppt_slide_count", "Bai.odp", "", "", "2", data.clone());
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
        let result = single_check("ppt_contains", "Bai.odp", "", "", "Xin chào", data);
        assert_eq!(result.status, PracticalCheckStatus::Passed, "{result:?}");
        // Thành phần khai báo quá lớn: không kết luận, không gợi ý sai.
        let big = vec![b'x'; MAX_ZIP_ENTRY_BYTES + 1];
        let data = zip_stored(&[("word/document.xml", &big)]);
        let result = single_check("doc_contains", "Bai.docx", "", "", "x", data);
        assert_eq!(
            result.status,
            PracticalCheckStatus::Inconclusive,
            "{result:?}"
        );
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
