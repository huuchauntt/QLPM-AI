//! Kiểm tra trên phòng máy (đợt 1 + đợt 2 + đợt 3 thực hành hỗn hợp) — phía máy giáo viên.
//!
//! Quản lý bộ đề đã lưu (`server_data/exams/*.exam`), một ca thi đang chạy
//! (`server_data/exam_session.txt`, khôi phục khi mở lại chương trình),
//! nhận bài làm niêm phong từ máy học sinh, chấm tự động phần trắc nghiệm,
//! hàng đợi chấm tự luận và xuất điểm CSV/XLSX.
//!
//! Module này KHÔNG tự mở HTTP/LAN: agent chính nối `http_api`/`lan_server`
//! vào [`ExamManager`] (bọc `Arc<ExamManager>`), cấp danh sách máy trạm cho
//! [`ExamManager::session_json`], gửi [`ExamManager::start_payloads`] xuống
//! máy học sinh và chuyển bài làm về [`ExamManager::record_answer`].
//!
//! Điểm dùng milli-điểm `i64` như `qlpm_common::exam` (1000 = 1 điểm).
//! `grade()` chấm phần khách quan; câu tự luận có bài làm chờ chấm nằm ở
//! `Grade::per_question` với cờ `None`, điểm tự luận giáo viên chấm cộng
//! thêm tại đây, tổng bị chặn ở `max_milli`. Điểm thang 10 = tổng / max *
//! 10, hai chữ số thập phân.

use crate::http_api::json_escape;
use qlpm_common::crypto::{aead_open, aead_seal, hex_decode, hex_encode, random_bytes, sha256};
use qlpm_common::exam::{
    base64_decode, base64_encode, decode_answers, describe_answer, describe_correct,
    deserialize_exam, encode_answers, exam_fingerprint, exam_missing_answers, exam_to_text,
    fold_vi, grade, matching_given, parse_exam_text_with_images, serialize_exam,
    strip_exam_answers, student_payload_json, translate_student_answers, validate_exam, Answer,
    Exam, ExamImage, Kind,
};
use qlpm_common::password::pbkdf2_hmac_sha256;
use qlpm_common::practical::{
    deserialize_practical_config, evaluate_practical, normalize_relative_path,
    practical_student_json, serialize_practical_config, serialize_practical_student_config,
    validate_practical_config, PracticalCheckStatus, PracticalConfig, PracticalEvaluation,
    PracticalFileData,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const SESSION_FILE: &str = "exam_session.txt";
const SESSIONS_DIR: &str = "exam_sessions";
/// Nhật ký tăng dần của các gói tự lưu/nộp lý thuyết: mỗi gói chỉ ghi
/// phần thay đổi của đúng một học sinh (kèm mã kiểm tra + fsync trước
/// khi xác nhận), thay vì ghi lại toàn bộ ca thi (bản chụp đề, file
/// dữ liệu ban đầu, cả danh sách lớp) sau mỗi lần học sinh sửa bài.
/// Mọi lần ghi đầy đủ [`persist_session`] là một lần "nén" nhật ký:
/// bản chụp mang mốc `journal_watermark` đã bao gồm các bản ghi tới
/// mốc đó rồi nhật ký bị xóa, nên mất điện giữa hai bước vẫn phát lại
/// đúng (bản ghi cũ hơn mốc bị bỏ qua).
const SESSION_JOURNAL_FILE: &str = "exam_session_journal.txt";
/// Nhật ký vượt ngưỡng này thì gói tự lưu kế tiếp ghi đầy đủ một lần
/// để nén, tránh file nhật ký phình vô hạn trong ca dài.
const SESSION_JOURNAL_COMPACT_BYTES: u64 = 4 * 1024 * 1024;
const EXAMS_DIR: &str = "exams";
const MAX_DURATION_MINS: u32 = 600;
/// Mở lại bài đã nộp khi ca đã kết thúc/hết giờ: cho thêm tối thiểu chừng
/// này giây để học sinh sửa/nộp lại, tránh mở lại mà đồng hồ vẫn ở 0.
const REOPEN_MIN_SECS: i64 = 300;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn jstr(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

fn jopt_i64(v: Option<i64>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    }
}

/// Milli-điểm -> số JSON gọn: 1500 -> `1.5`, 2000 -> `2`, 250 -> `0.25`.
fn milli_json(milli: i64) -> String {
    let whole = milli / 1000;
    let frac = milli % 1000;
    if frac == 0 {
        return whole.to_string();
    }
    let mut frac_s = format!("{frac:03}");
    while frac_s.ends_with('0') {
        frac_s.pop();
    }
    format!("{whole}.{frac_s}")
}

/// Điểm thang 10 (2 chữ số thập phân) từ milli-điểm; max=0 -> 0.
fn score10(total_milli: i64, max_milli: i64) -> f64 {
    if max_milli == 0 {
        return 0.0;
    }
    ((total_milli as f64 / max_milli as f64) * 1000.0).round() / 100.0
}

fn kind_str(kind: &Kind) -> &'static str {
    kind.code()
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}-{}", now_unix(), hex_encode(&random_bytes(6)))
}

fn random_seed() -> u64 {
    let bytes = random_bytes(8);
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&bytes[..8]);
    // Seed 0 vẫn dùng được nhưng tránh để phân biệt "chưa gán" khi đọc file.
    u64::from_le_bytes(buf) | 1
}

/// Escape trường cho file ca thi: `\`, tab, xuống dòng. Trường đã escape
/// không bao giờ chứa tab/xuống dòng thật nên tách dòng/cột là an toàn.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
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

/// Ghi atomic: ghi file tạm cùng thư mục rồi rename đè. Mất điện giữa chừng
/// chỉ hỏng file tạm, file thật còn nguyên bản trước.
fn atomic_write(path: &Path, content: &[u8]) -> Result<(), String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Không tạo được thư mục {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)
            .map_err(|e| format!("Không ghi được {}: {e}", tmp.display()))?;
        file.write_all(content)
            .map_err(|e| format!("Không ghi được {}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("Không đồng bộ được {}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Không lưu được {}: {e}", path.display())
    })
}

/// Phần thay đổi của một gói tự lưu/nộp lý thuyết, ghi tăng dần vào
/// nhật ký thay vì ghi lại toàn bộ ca. Mọi trường là giá trị tuyệt
/// đối sau khi áp gói, nên phát lại nhiều lần vẫn cho cùng kết quả.
struct AnswerJournalRecord {
    journal_seq: u64,
    session_id: String,
    machine_id: String,
    student_seq: u64,
    submitted: bool,
    submitted_unix: Option<i64>,
    focus: u32,
    last_seen_unix: Option<i64>,
    collect_requested: bool,
    answers: Vec<Answer>,
    /// Điểm tự luận còn giữ sau khi xóa điểm của câu vừa sửa.
    essay_scores: Vec<(String, i64, String)>,
    /// Vi phạm tổng hợp từ số lần chuyển cửa sổ (máy bản cũ), nếu có.
    added_violation: Option<Violation>,
    state: SessionState,
}

fn session_journal_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SESSION_JOURNAL_FILE)
}

/// Xóa nhật ký sau khi bản chụp đầy đủ (đã mang mốc bao gồm mọi bản
/// ghi trong nhật ký) nằm an toàn trên đĩa. Xóa không được thì cắt
/// rỗng; cả hai đều không được mới báo lỗi.
fn clear_session_journal(data_dir: &Path) -> Result<(), String> {
    let path = session_journal_path(data_dir);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(remove_err) => {
            let truncated = std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&path)
                .and_then(|file| file.sync_all());
            truncated.map_err(|_| {
                format!(
                    "Không xóa/cắt rỗng được nhật ký tự lưu {}: {remove_err}",
                    path.display()
                )
            })
        }
    }
}

fn serialize_answer_journal_record(record: &AnswerJournalRecord) -> String {
    let mut fields: Vec<String> = vec![
        "answer".to_string(),
        record.journal_seq.to_string(),
        esc(&record.session_id),
        esc(&record.machine_id),
        record.student_seq.to_string(),
        (record.submitted as u8).to_string(),
        record
            .submitted_unix
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".to_string()),
        record.focus.to_string(),
        record
            .last_seen_unix
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".to_string()),
        (record.collect_requested as u8).to_string(),
        esc(&encode_answers(&record.answers)),
        record.state.as_str().to_string(),
        record.essay_scores.len().to_string(),
    ];
    for (qid, points, comment) in &record.essay_scores {
        fields.push(esc(qid));
        fields.push(points.to_string());
        fields.push(esc(comment));
    }
    fields.push(record.added_violation.is_some().to_string());
    if let Some(v) = &record.added_violation {
        fields.push(esc(&v.id));
        fields.push(v.unix.to_string());
        fields.push(v.kind_code.to_string());
        fields.push(v.severity.to_string());
        fields.push(esc(&v.detail));
        fields.push(esc(&v.active_app));
        fields.push(esc(&v.window_title));
        fields.push(esc(&v.status));
        fields.push(esc(&v.teacher_note));
        fields.push(
            v.handled_unix
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".to_string()),
        );
    }
    let prefix = fields.join("\t");
    let checksum = hex_encode(&sha256(prefix.as_bytes()));
    format!("{prefix}\t{checksum}\n")
}

fn parse_answer_journal_record(line: &str) -> Option<AnswerJournalRecord> {
    let (prefix, checksum) = line.rsplit_once('\t')?;
    if hex_encode(&sha256(prefix.as_bytes())) != checksum {
        return None;
    }
    let fields: Vec<String> = prefix.split('\t').map(unesc).collect();
    if fields.len() < 14 || fields[0] != "answer" {
        return None;
    }
    let essay_count: usize = fields[12].parse().ok()?;
    let violation_at = 13usize.checked_add(essay_count.checked_mul(3)?)?;
    if fields.len() <= violation_at {
        return None;
    }
    let mut essay_scores = Vec::with_capacity(essay_count);
    for i in 0..essay_count {
        let at = 13 + i * 3;
        essay_scores.push((
            fields[at].clone(),
            fields[at + 1].parse().ok()?,
            fields[at + 2].clone(),
        ));
    }
    let added_violation = match fields[violation_at].as_str() {
        "false" if fields.len() == violation_at + 1 => None,
        "true" if fields.len() == violation_at + 11 => {
            let at = violation_at + 1;
            Some(Violation {
                id: fields[at].clone(),
                unix: fields[at + 1].parse().ok()?,
                kind_code: fields[at + 2].parse().ok()?,
                severity: fields[at + 3].parse().ok()?,
                detail: fields[at + 4].clone(),
                active_app: fields[at + 5].clone(),
                window_title: fields[at + 6].clone(),
                status: fields[at + 7].clone(),
                teacher_note: fields[at + 8].clone(),
                handled_unix: fields[at + 9].parse().ok(),
            })
        }
        _ => return None,
    };
    Some(AnswerJournalRecord {
        journal_seq: fields[1].parse().ok()?,
        session_id: fields[2].clone(),
        machine_id: fields[3].clone(),
        student_seq: fields[4].parse().ok()?,
        submitted: fields[5] == "1",
        submitted_unix: fields[6].parse().ok(),
        focus: fields[7].parse().ok()?,
        last_seen_unix: fields[8].parse().ok(),
        collect_requested: fields[9] == "1",
        answers: decode_answers(&fields[10]).ok()?,
        state: SessionState::parse(&fields[11]),
        essay_scores,
        added_violation,
    })
}

/// Ghi nối một bản ghi và fsync trước khi xác nhận cho máy học sinh:
/// mất điện sau xác nhận thì bản ghi vẫn còn. Ghi lỗi giữa chừng thì
/// cắt file về đúng độ dài cũ để lần ghi sau không nối vào đuôi hỏng.
fn append_answer_journal(data_dir: &Path, record: &AnswerJournalRecord) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("Không tạo được thư mục {}: {e}", data_dir.display()))?;
    let path = session_journal_path(data_dir);
    let len_before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let line = serialize_answer_journal_record(record);
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("Không mở được nhật ký tự lưu {}: {e}", path.display()))?;
        file.write_all(line.as_bytes())
            .map_err(|e| format!("Không ghi được nhật ký tự lưu {}: {e}", path.display()))?;
        file.sync_all()
            .map_err(|e| format!("Không đồng bộ được nhật ký tự lưu {}: {e}", path.display()))
    })();
    if result.is_err() {
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_len(len_before);
            let _ = file.sync_all();
        }
    }
    result
}

fn apply_answer_journal_record(session: &mut Session, record: &AnswerJournalRecord) {
    if record.session_id != session.id || record.journal_seq <= session.journal_watermark {
        return;
    }
    let Some(student) = session.student_mut(&record.machine_id) else {
        return;
    };
    student.seq = record.student_seq;
    student.answers = record.answers.clone();
    student.submitted = record.submitted;
    student.submitted_unix = record.submitted_unix;
    student.focus = record.focus;
    student.last_seen_unix = record.last_seen_unix;
    student.collect_requested = record.collect_requested;
    student.essay_scores = record.essay_scores.clone();
    if let Some(violation) = &record.added_violation {
        if !student.violations.iter().any(|v| v.id == violation.id) {
            student.violations.push(violation.clone());
        }
    }
    session.state = record.state;
    session.journal_watermark = record.journal_seq;
}

/// Phát lại nhật ký lên bản chụp vừa nạp. Dòng hỏng/sai mã kiểm tra
/// (ghi dở khi mất điện) bị bỏ qua; đuôi file không có ký tự xuống
/// dòng là bản ghi chưa ghi trọn (chưa từng được xác nhận) nên cắt
/// bỏ để lần ghi nối sau không dính vào đuôi hỏng.
fn replay_answer_journal(data_dir: &Path, session: &mut Session) {
    let path = session_journal_path(data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let mut offset = 0usize;
    while offset < bytes.len() {
        let Some(newline) = bytes[offset..].iter().position(|b| *b == b'\n') else {
            // Đuôi ghi dở: cắt về cuối dòng trọn gần nhất.
            if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
                let _ = file.set_len(offset as u64);
                let _ = file.sync_all();
            }
            break;
        };
        let line_bytes = &bytes[offset..offset + newline];
        offset += newline + 1;
        let Ok(line) = std::str::from_utf8(line_bytes) else {
            eprintln!("[exam] Nhật ký tự lưu có dòng hỏng, bỏ qua dòng đó.");
            continue;
        };
        match parse_answer_journal_record(line.trim_end_matches('\r')) {
            Some(record) => apply_answer_journal_record(session, &record),
            None => {
                eprintln!("[exam] Nhật ký tự lưu có dòng sai mã kiểm tra, bỏ qua dòng đó.")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionState {
    Waiting,
    Running,
    /// Giáo viên tạm dừng ca (đợt 2): đồng hồ đóng băng, học sinh không
    /// sửa bài được, bài tự lưu đến muộn vẫn được nhận để không mất bài.
    Paused,
    /// Hết giờ: không nhận sửa bài nữa, nhưng vẫn nhận gói niêm phong cuối
    /// (submitted=true) để không mất bài khi mạng chậm.
    Expired,
    /// Giáo viên bấm kết thúc ca nhưng còn máy chưa thu/kiểm chứng đủ:
    /// vẫn giữ khóa, vẫn nhận bài niêm phong/thực hành, chưa mở khóa.
    Closing,
    /// Giáo viên bấm kết thúc ca và mọi máy đã thu/kiểm chứng đủ
    /// (hoặc giáo viên ép kết thúc sau cảnh báo).
    Finished,
}

impl SessionState {
    fn as_str(self) -> &'static str {
        match self {
            SessionState::Waiting => "waiting",
            SessionState::Running => "running",
            SessionState::Paused => "paused",
            SessionState::Expired => "expired",
            SessionState::Closing => "closing",
            SessionState::Finished => "finished",
        }
    }
    fn parse(s: &str) -> SessionState {
        match s {
            "waiting" => SessionState::Waiting,
            "paused" => SessionState::Paused,
            "expired" => SessionState::Expired,
            "closing" => SessionState::Closing,
            "finished" => SessionState::Finished,
            _ => SessionState::Running,
        }
    }
}

/// Ảnh chụp một ca đang cần máy chủ bảo vệ khỏi lệnh nguy hiểm ngoài
/// luồng kiểm tra (tắt/khởi động máy, Dọn Desktop, tắt/mở ứng dụng,
/// mở Internet/USB, điều khiển từ xa, gửi/thu thường, đổi khóa lệch
/// trạng thái ca, cập nhật máy học sinh).
///
/// Bảng trạng thái:
/// - `waiting` + phòng chờ đang mở: bảo vệ (màn chọn danh tính đang
///   chiếm máy; phía máy chủ mở rộng tới mọi máy đang kết nối của
///   phòng, kể cả máy chưa gắn tên).
/// - `running` / `paused` / `expired` / `closing`: bảo vệ các máy có
///   học sinh chưa thu/kiểm chứng đủ (lý thuyết đã nộp nhưng thực
///   hành chưa kiểm chứng đủ vẫn được bảo vệ).
/// - `waiting` chưa mở phòng chờ và `finished`: không bảo vệ, giáo
///   viên chuẩn bị/cập nhật máy trước ca hoặc xử lí máy sau ca được.
///
/// Gồm cả ca đã lưu riêng (`active = false`, ví dụ ca hết giờ giáo
/// viên chuyển sang xem ca khác nhưng bài chưa thu đủ): lệnh nguy
/// hiểm vẫn phải né đúng máy của ca đó và giao diện cần `session_id`
/// để mở đúng ca, không mở ca đang chọn nhầm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExamGuardSession {
    pub session_id: String,
    pub class_name: String,
    /// Phòng của ca; rỗng = ca cũ chưa gán phòng (coi như phòng hiện tại).
    pub room_name: String,
    /// `waiting|running|paused|expired|closing` (ca lưu riêng đã quá
    /// giờ được báo là `expired` dù file còn ghi `running`).
    pub state: String,
    pub lobby_open: bool,
    /// Ca đang được chọn/điều khiển trực tiếp (`inner.session`).
    pub active: bool,
    /// Học sinh có mặt chưa thu/kiểm chứng đủ bài.
    pub uncollected_count: usize,
    /// Máy trong danh sách lớp cần bảo vệ (chưa thu đủ + máy cũ/đích
    /// của lượt chuyển máy đang chờ). Phòng chờ: máy chủ bổ sung mọi
    /// máy đang kết nối của phòng khi xét lệnh.
    pub protected_machine_ids: Vec<String>,
    /// Phần khóa ca thi áp dụng `(Internet, USB, ứng dụng)`. Phòng
    /// chờ chưa áp khóa nên cả ba đều `false` (trạng thái mong muốn
    /// lúc đó là giữ nguyên trạng thái hiện tại của máy).
    pub applied_locks: (bool, bool, bool),
}

impl ExamGuardSession {
    pub fn state_label(&self) -> &'static str {
        match self.state.as_str() {
            "waiting" if self.lobby_open => "đang mở phòng chờ",
            "waiting" => "đang chờ mở",
            "running" => "đang làm bài",
            "paused" => "đang tạm dừng",
            "expired" => "đã hết giờ, đang chờ thu bài",
            "closing" => "đang thu bài để kết thúc",
            "finished" => "đã kết thúc",
            _ => "chưa kết thúc",
        }
    }

    /// Ca có thuộc phòng `room_name` không (ca cũ rỗng phòng coi như
    /// thuộc phòng hiện tại).
    pub fn matches_room(&self, room_name: &str) -> bool {
        self.room_name.is_empty() || self.room_name == room_name
    }
}

/// Một sự kiện vi phạm trong giờ kiểm tra (đợt 2). Chỉ ghi nhật ký để
/// giáo viên xem/xử lí — hệ thống không tự hủy bài hay trừ điểm.
#[derive(Debug, Clone)]
struct Violation {
    id: String,
    unix: i64,
    kind_code: u8,
    /// 1 nhẹ, 2 trung bình, 3 nặng.
    severity: u8,
    detail: String,
    active_app: String,
    window_title: String,
    /// new | reviewed | confirmed | dismissed
    status: String,
    teacher_note: String,
    handled_unix: Option<i64>,
}

fn violation_label(kind_code: u8) -> &'static str {
    match kind_code {
        1 => "Chuyển khỏi cửa sổ làm bài",
        2 => "Cửa sổ làm bài bị ẩn/thu nhỏ",
        3 => "Thử sao chép/cắt nội dung",
        4 => "Thử dán/thả nội dung vào bài",
        5 => "Mở menu chuột phải",
        6 => "Phím tắt bị chặn",
        7 => "Thử mở DevTools",
        8 => "Thử đóng cửa sổ làm bài",
        10 => "Mở ứng dụng ngoài danh sách thực hành",
        11 => "Sự kiện file/thư mục thực hành",
        _ => "Sự kiện bất thường khác",
    }
}

fn violation_severity(kind_code: u8, repeat_count: usize) -> u8 {
    let base = match kind_code {
        7 | 8 | 10 => 3,
        1 | 2 | 6 => 2,
        _ => 1,
    };
    // Lặp lại nhiều lần cùng loại: nâng mức để giáo viên chú ý.
    if repeat_count >= 3 && base < 3 {
        base + 1
    } else {
        base
    }
}

/// Một lần sửa đáp án sau thi + chấm lại (đợt 2): giữ điểm cũ/mới từng
/// học sinh, lí do và thời điểm để phúc khảo.
#[derive(Debug, Clone)]
struct KeyChange {
    unix: i64,
    qid: String,
    old_correct: Vec<String>,
    new_correct: Vec<String>,
    reason: String,
    /// (student_id, điểm tổng cũ milli, điểm tổng mới milli)
    scores: Vec<(String, i64, i64)>,
}

/// Thông tin máy trạm do lan_server cấp cho kiểm tra sẵn sàng chi tiết.
#[derive(Debug, Clone, Default)]
pub struct StationInfo {
    pub machine_id: String,
    pub online: bool,
    pub exam_cap: bool,
    pub exam_v2_cap: bool,
    pub exam_v3_cap: bool,
    /// Agent hỗ trợ phòng chờ kiểu B (AGENT_CAP_EXAM_V4).
    pub exam_v4_cap: bool,
    /// Số máy giáo viên đặt (hiện trên màn xác nhận danh tính).
    pub machine_number: String,
    /// Tên điểm danh đầu tiết dạng "Họ tên (Lớp)" nếu đã điểm danh;
    /// chỉ dùng gợi ý chọn tên trong phòng chờ, không tự xác nhận.
    pub checkin_name: String,
    pub version: String,
    pub locked: bool,
    pub internet_lock: bool,
    pub usb_locked: bool,
    pub usb_lock_error: String,
    pub active_app: String,
    pub window_title: String,
    pub user_name: String,
    pub hostname: String,
    pub last_seen_unix: Option<i64>,
}

/// Báo cáo dò sẵn sàng một máy trả về (gói ExamReadiness đợt 2).
#[derive(Debug, Clone)]
pub struct ProbeReport {
    pub probe_id: String,
    pub agent_version: String,
    pub exam_active: bool,
    pub session_id: String,
    pub payload_images: u32,
    pub payload_image_bytes: u32,
    pub webview_ok: bool,
    pub clock_unix: i64,
    pub user_name: String,
    pub hostname: String,
    pub internet_locked: bool,
    pub usb_locked: bool,
    pub screen_locked: bool,
    pub received_unix: i64,
}

/// Đề có dùng tính năng đợt 2 (cần agent quảng bá AGENT_CAP_EXAM_V2) không.
fn exam_needs_v2(exam: &Exam) -> bool {
    !exam.groups.is_empty()
        || !exam.images.is_empty()
        || exam
            .questions
            .iter()
            .any(|q| matches!(q.kind, Kind::Multi | Kind::Matching))
}

fn version_at_least(version: &str, want: (u32, u32, u32)) -> bool {
    let mut parts = version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let got = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    got >= want
}

/// Định dạng thời điểm unix theo giờ Việt Nam (UTC+7) cho phiếu/nhật ký.
fn fmt_unix_vn(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let t = unix + 7 * 3600;
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    // Thuật toán civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{:02}:{:02}:{:02} {:02}/{:02}/{}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60,
        d,
        m,
        y
    )
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Debug, Clone)]
struct PracticalStoredFile {
    relative_path: String,
    size: u64,
    sha256_hex: String,
    /// Đường dẫn tương đối dưới data_dir máy giáo viên.
    saved_relative: String,
}

#[derive(Debug, Clone)]
pub struct PracticalRecordOutcome {
    pub accepted: bool,
    pub message: String,
    /// Cảnh báo không phải lỗi thu bài (ứng dụng còn mở/file khóa):
    /// hiện cho giáo viên cả khi lượt thu trọn, tách khỏi `problems`
    /// và không làm `complete=false`.
    pub warning: String,
    pub complete: bool,
    /// Manifest được phép xóa trên máy học sinh sau khi máy giáo viên đã
    /// lưu + đọc lại kiểm chứng đủ file bắt buộc (pha 2). None = giữ nguyên.
    pub delete_manifest: Option<String>,
    /// Máy này vừa thu/kiểm chứng đủ trong lúc đóng ca: lan_server gửi
    /// lệnh mở khóa riêng cho máy này sau lệnh xóa bản học sinh.
    pub unlock_machine: bool,
    /// Ca vừa chuyển Closing -> Finished vì mọi máy đã đủ.
    pub session_finished: bool,
}

/// Kết quả một lượt học sinh tự chọn danh tính trong phòng chờ.
#[derive(Debug, Clone)]
pub struct LobbyClaimOutcome {
    pub accepted: bool,
    pub message: String,
    pub student_id: String,
    pub student_name: String,
}

#[derive(Debug, Clone)]
struct StudentState {
    student_id: String,
    name: String,
    machine_id: String,
    /// present | absent | exempt. Vắng/miễn thi giữ dòng, không gán máy.
    attendance_status: String,
    /// Nguồn gắn máy trong phòng chờ kiểu B: "" chưa gắn |
    /// preassigned giáo viên gán trước | self học sinh tự chọn |
    /// teacher giáo viên gán/chuyển trong phòng chờ |
    /// teacher_confirmed giáo viên xác nhận thay (máy cũ/hỏng).
    identity_source: String,
    /// Học sinh đã bấm xác nhận đúng họ tên/lớp/số máy trên chính máy
    /// được gắn (hoặc giáo viên xác nhận thay, có ghi nhật ký).
    /// Gán trước/chuyển máy chưa xác nhận thì chưa bắt đầu ca được.
    identity_confirmed: bool,
    identity_unix: Option<i64>,
    /// Seed xáo trộn riêng của học sinh này (thứ tự câu/đáp án khác nhau).
    seed: u64,
    /// Số thứ tự gói bài làm mới nhất đã nhận; gói cũ hơn bị bỏ qua.
    seq: u64,
    answers: Vec<Answer>,
    submitted: bool,
    submitted_unix: Option<i64>,
    /// Số lần cảnh báo chuyển cửa sổ máy học sinh báo về.
    focus: u32,
    last_seen_unix: Option<i64>,
    /// Giáo viên đã bấm "Thu bài" máy này, chờ máy niêm phong gửi về.
    collect_requested: bool,
    /// Điểm tự luận đã chấm: (qid, milli-điểm, nhận xét).
    essay_scores: Vec<(String, i64, String)>,
    /// Nhật ký vi phạm đợt 2.
    violations: Vec<Violation>,
    /// Sự kiện vòng đời bài: (unix, loại, chi tiết) — chuyển máy, mở lại…
    events: Vec<(i64, String, String)>,
    /// Thực hành đợt 3: not_started|autosaved|submitted|collected|
    /// incomplete|error|deleted|reopened.
    practical_status: String,
    practical_files: Vec<PracticalStoredFile>,
    practical_evaluation: Option<PracticalEvaluation>,
    /// Điểm tiêu chí giáo viên quyết định: (criterion_id, milli, nhận xét).
    practical_scores: Vec<(String, i64, String)>,
    practical_last_unix: Option<i64>,
    practical_message: String,
    /// Cảnh báo ứng dụng còn mở/file khóa của lượt thu gần nhất, tách
    /// khỏi `practical_message` (lỗi/trạng thái) để hiện riêng.
    practical_warning: String,
    practical_collect_requested: bool,
}

impl StudentState {
    fn is_absent_or_exempt(&self) -> bool {
        matches!(self.attendance_status.as_str(), "absent" | "exempt")
    }
    fn answered_count(&self) -> usize {
        self.answers
            .iter()
            .filter(|a| a.values.iter().any(|v| !v.trim().is_empty()) || !a.text.trim().is_empty())
            .count()
    }
    fn essay_milli(&self) -> i64 {
        self.essay_scores.iter().map(|(_, p, _)| *p).sum()
    }
    fn practical_score(&self, criterion_id: &str) -> Option<(i64, &str)> {
        self.practical_scores
            .iter()
            .find(|(id, _, _)| id == criterion_id)
            .map(|(_, p, c)| (*p, c.as_str()))
    }
    fn essay_score(&self, qid: &str) -> Option<(i64, &str)> {
        self.essay_scores
            .iter()
            .find(|(q, _, _)| q == qid)
            .map(|(_, p, c)| (*p, c.as_str()))
    }
}

/// Trạng thái danh tính một dòng danh sách lớp trong phòng chờ:
/// absent|exempt|unclaimed|preassigned|claimed|teacher_assigned|
/// teacher_confirmed. Giao diện giáo viên và payload học sinh dùng
/// chung một cách gọi này.
fn identity_status(student: &StudentState) -> &'static str {
    if student.attendance_status == "absent" {
        return "absent";
    }
    if student.attendance_status == "exempt" {
        return "exempt";
    }
    if student.machine_id.trim().is_empty() {
        return "unclaimed";
    }
    if student.identity_confirmed {
        return if student.identity_source == "teacher_confirmed" {
            "teacher_confirmed"
        } else {
            "claimed"
        };
    }
    if student.identity_source == "teacher" {
        "teacher_assigned"
    } else {
        "preassigned"
    }
}

/// Gấp dấu tiếng Việt + thường hóa để đối chiếu gợi ý điểm danh với
/// danh sách lớp (học sinh gõ thiếu dấu vẫn gợi ý đúng, nhưng chỉ gợi
/// ý khi khớp duy nhất một học sinh có mặt).
fn fold_vn_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().to_lowercase().chars() {
        let folded = match ch {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ'
            | 'ẩ' | 'ẫ' | 'ậ' => 'a',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => {
                'e'
            }
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ'
            | 'ở' | 'ỡ' | 'ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => {
                'u'
            }
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
            'đ' => 'd',
            other => other,
        };
        if folded.is_alphanumeric() {
            out.push(folded);
        } else if !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

#[derive(Debug, Clone)]
struct Session {
    id: String,
    /// Phòng máy ca thi thuộc về (tên phòng lúc phát đề). Mọi đường
    /// gửi đề/lệnh/khóa/thu/mở khóa phải khớp phòng này với phòng máy
    /// đang kết nối: máy ở phòng khác trùng mã (MAY01) không được
    /// nhận đề/khóa/lease của ca này. Rỗng = ca cũ lưu trước khi có
    /// trường này; khi khôi phục, máy giáo viên gán phòng hiện tại
    /// bằng `bind_legacy_session_room` (xem lan_server lúc khởi động)
    /// rồi lưu lại, nên rỗng chỉ còn tồn tại trước bước gán đó.
    room_name: String,
    /// Ca vừa hết giờ nhưng lệnh thu bài chưa phát thành công tới các
    /// máy đang kết nối. Cờ bền vững này là dự phòng để lệnh thu không
    /// mất khi hết giờ bị kích hoạt bởi một đường không phát lệnh
    /// (nộp bài đúng giây hết giờ, đóng panel Kiểm tra tắt poll trạng
    /// thái, khởi động lại máy giáo viên): luồng nền phía máy giáo
    /// viên kiểm tra định kỳ, phát lệnh rồi mới xóa cờ. Máy ngoại
    /// tuyến lúc phát vẫn được thu khi kết nối lại qua
    /// `collect_requested`/`practical_collect_requested` như cũ.
    expire_broadcast_pending: bool,
    /// Bản chụp đề tại thời điểm phát: sửa/xóa bộ đề sau đó không đổi ca
    /// đang chạy, và khôi phục ca không phụ thuộc file đề còn hay mất.
    exam: Exam,
    class_name: String,
    duration_mins: u32,
    started_unix: i64,
    ends_unix: i64,
    show_score: bool,
    lock_internet: bool,
    state: SessionState,
    /// Thời gian còn lại đóng băng khi tạm dừng (giây).
    paused_remaining_secs: i64,
    /// Lịch sử sửa đáp án + chấm lại (đợt 2).
    key_history: Vec<KeyChange>,
    /// Danh sách lớp đã khóa lúc phát đề, đúng thứ tự giáo viên nhập.
    roster: Vec<StudentState>,
    practical: PracticalConfig,
    practical_folder: String,
    starter_data: Vec<PracticalFileData>,
    /// Chuyển máy hai pha đang chờ thu/kiểm chứng máy cũ:
    /// (máy cũ, máy đích, lý do, thời điểm yêu cầu).
    pending_transfer: Option<(String, String, String, i64, bool)>,
    /// Phòng chờ kiểu B đang mở cho ca chờ này: học sinh tự chọn tên
    /// trên máy bất kỳ, giáo viên gán/chuyển/mở khóa song song.
    /// Chỉ đúng khi state=Waiting; bắt đầu ca thì tắt.
    lobby_open: bool,
    lobby_opened_unix: i64,
    /// Nhật ký danh tính phòng chờ: (unix, loại, chi tiết) — mở/đóng
    /// phòng chờ, tự chọn, trùng tên bị từ chối, gán trước, chuyển
    /// máy, mở khóa chọn nhầm, vắng/miễn thi, bắt đầu đồng loạt.
    identity_log: Vec<(i64, String, String)>,
    /// Mốc bản ghi nhật ký tự lưu mới nhất đã áp dụng vào trạng thái
    /// này. Bản chụp đầy đủ ghi mốc này; khi khôi phục chỉ phát lại
    /// bản ghi có số thứ tự lớn hơn mốc của bản chụp.
    journal_watermark: u64,
}

impl Session {
    /// Ca có thuộc phòng `room_name` không. Ca cũ chưa gán phòng
    /// (rỗng) coi như thuộc phòng hiện tại — lan_server gán phòng
    /// hiện tại ngay khi khởi động nên trạng thái rỗng không kéo dài
    /// qua một lần chuyển phòng.
    fn matches_room(&self, room_name: &str) -> bool {
        self.room_name.is_empty() || self.room_name == room_name
    }
    fn remaining_secs(&self, now: i64) -> i64 {
        if self.state == SessionState::Paused {
            return self.paused_remaining_secs.max(0);
        }
        (self.ends_unix - now).max(0)
    }
    fn student_mut(&mut self, machine_id: &str) -> Option<&mut StudentState> {
        self.roster.iter_mut().find(|s| s.machine_id == machine_id)
    }
    fn student(&self, machine_id: &str) -> Option<&StudentState> {
        self.roster.iter().find(|s| s.machine_id == machine_id)
    }
    fn log_identity(&mut self, kind: &str, detail: String) {
        self.identity_log
            .push((now_unix(), kind.to_string(), detail));
        // Nhật ký danh tính một ca lớp thường vài trăm dòng; giữ trần
        // để học sinh bấm chọn lặp lại không phình file ca vô hạn.
        if self.identity_log.len() > 2000 {
            let excess = self.identity_log.len() - 2000;
            self.identity_log.drain(0..excess);
        }
    }
}

fn practical_verified(student: &StudentState) -> bool {
    matches!(
        student.practical_status.as_str(),
        "submitted" | "collected" | "deleted"
    ) && student
        .practical_evaluation
        .as_ref()
        .map(|e| e.complete && e.missing_files.is_empty())
        .unwrap_or(false)
}

/// Tách cảnh báo file khóa khỏi thông điệp máy học sinh gửi về.
/// Agent ghép cảnh báo vào cuối `agent_message` (cả khi lượt thu trọn
/// lẫn khi có lỗi thật); phía giáo viên phải tách ra để cảnh báo hiện
/// riêng và không biến lượt thu trọn thành chưa trọn/lỗi. Trả
/// `(phần còn lại, cảnh báo)`.
fn split_agent_warning(agent_message: &str) -> (String, String) {
    const MARKER: &str = "Cảnh báo (không phải lỗi thu bài):";
    match agent_message.find(MARKER) {
        Some(at) => {
            let rest = agent_message[..at]
                .trim()
                .trim_end_matches([';', '.'])
                .trim()
                .to_string();
            (rest, agent_message[at..].trim().to_string())
        }
        None => (agent_message.trim().to_string(), String::new()),
    }
}

/// File quá lớn không nạp vào RAM để chấm tự động: các kiểm tra trỏ
/// tới file đó là *không kết luận được* (không phải chưa đạt/0 điểm
/// của học sinh). Đếm lại `inconclusive_checks` từ trạng thái cuối
/// của từng kiểm tra để không trùng/thiếu khi nhiều kiểm tra cùng
/// trỏ một file hoặc kiểm tra đã không kết luận từ trước.
fn mark_too_large_checks_inconclusive(
    evaluation: &mut PracticalEvaluation,
    config: &PracticalConfig,
    too_large_for_auto: &[String],
) {
    if too_large_for_auto.is_empty() {
        return;
    }
    for result in &mut evaluation.results {
        let on_too_large = config.checks.iter().any(|check| {
            check.id == result.check_id
                && too_large_for_auto
                    .iter()
                    .any(|path| path.eq_ignore_ascii_case(&check.relative_path))
        });
        if on_too_large {
            result.status = PracticalCheckStatus::Inconclusive;
            result.passed = false;
            result.points_milli = 0;
            result.detail = "Không kết luận được: file quá lớn để kiểm tra tự động chắc chắn; giáo viên mở file chấm tay.".to_string();
        }
    }
    evaluation.inconclusive_checks = evaluation
        .results
        .iter()
        .filter(|r| r.status == PracticalCheckStatus::Inconclusive)
        .count();
    evaluation.auto_by_criterion.clear();
    evaluation.auto_milli = 0;
    for criterion in &config.criteria {
        let auto: i64 = evaluation
            .results
            .iter()
            .filter(|r| r.criterion_id == criterion.id)
            .map(|r| r.points_milli)
            .sum::<i64>()
            .min(criterion.max_milli);
        evaluation.auto_milli += auto;
        evaluation
            .auto_by_criterion
            .push((criterion.id.clone(), auto));
    }
}

fn student_fully_collected(session: &Session, student: &StudentState) -> bool {
    student.is_absent_or_exempt()
        || student.submitted && (!session.practical.enabled || practical_verified(student))
}

fn maybe_finish_closing(session: &mut Session) -> bool {
    if session.state == SessionState::Closing
        && session
            .roster
            .iter()
            .all(|student| student_fully_collected(session, student))
    {
        session.state = SessionState::Finished;
        true
    } else {
        false
    }
}

fn clear_manual_scores(student: &mut StudentState) -> (i64, i64) {
    let essay = student.essay_milli();
    let practical: i64 = student.practical_scores.iter().map(|(_, p, _)| *p).sum();
    student.essay_scores.clear();
    student.practical_scores.clear();
    (essay, practical)
}

/// Phân tích đáp án sửa sau thi theo loại câu (xem correct_answer).
fn parse_correct_text(
    question: &qlpm_common::exam::Question,
    text: &str,
) -> Result<Vec<String>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Đáp án mới đang trống.".to_string());
    }
    match question.kind {
        Kind::Mcq => {
            for ch in text.chars() {
                let id = ch.to_ascii_uppercase().to_string();
                if question.options.iter().any(|(oid, _)| oid == &id) {
                    return Ok(vec![id]);
                }
            }
            Err("Đáp án trắc nghiệm phải là một chữ cái phương án, ví dụ C.".to_string())
        }
        Kind::Multi => {
            let mut out: Vec<String> = Vec::new();
            for ch in text.chars() {
                let id = ch.to_ascii_uppercase().to_string();
                if question.options.iter().any(|(oid, _)| oid == &id) && !out.contains(&id) {
                    out.push(id);
                }
            }
            if out.len() < 2 {
                return Err("Câu nhiều đáp án cần ít nhất 2 đáp án đúng, ví dụ A, C.".to_string());
            }
            Ok(out)
        }
        Kind::TrueFalse => {
            let tokens: Vec<String> = text
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .filter(|t| !t.is_empty())
                .map(|t| t.to_ascii_lowercase())
                .collect();
            let mapped: Option<Vec<String>> = tokens
                .iter()
                .map(|t| match t.as_str() {
                    "1" | "d" | "dung" | "đúng" | "true" => Some("1".to_string()),
                    "0" | "s" | "sai" | "false" => Some("0".to_string()),
                    _ => None,
                })
                .collect();
            match mapped {
                Some(values) if values.len() == question.options.len() => Ok(values),
                _ => Err(format!(
                    "Đáp án Đúng/Sai cần {} giá trị theo thứ tự ý, ví dụ 1,0,1,0.",
                    question.options.len()
                )),
            }
        }
        Kind::Fill => {
            let values: Vec<String> = text.split(';').map(|v| v.trim().to_string()).collect();
            if values.len() != question.correct.len()
                || values
                    .iter()
                    .any(|v| v.split('|').all(|a| a.trim().is_empty()))
            {
                return Err(format!(
                    "Đáp án điền khuyết cần {} chỗ trống ngăn bằng dấu ; (đáp án thay thế ngăn bằng |).",
                    question.correct.len()
                ));
            }
            Ok(values)
        }
        Kind::Matching => {
            let mut out = vec![String::new(); question.options.len()];
            for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
                if let Some((left, right)) = token.split_once(['-', '=', ':', '>']) {
                    if let Ok(n) = left.trim().parse::<usize>() {
                        if n >= 1 && n <= out.len() {
                            out[n - 1] = right.trim().to_ascii_lowercase();
                        }
                    }
                }
            }
            if out.iter().any(|v| v.is_empty()) {
                return Err("Đáp án ghép nối cần đủ cặp, ví dụ 1=b, 2=a, 3=c.".to_string());
            }
            Ok(out)
        }
        Kind::Essay => Ok(vec![text.to_string()]),
    }
}

/// Điểm của một học sinh tại thời điểm hiện tại.
struct StudentGrade {
    auto_milli: i64,
    essay_milli: i64,
    theory_scaled_milli: i64,
    practical_auto_milli: i64,
    practical_manual_milli: Option<i64>,
    practical_final_milli: i64,
    practical_pending: usize,
    total_milli: i64,
    max_milli: i64,
    pending_qids: Vec<String>,
}

fn grade_student(session: &Session, student: &StudentState) -> StudentGrade {
    let g = grade(&session.exam, &student.answers);
    let pending: Vec<String> = g
        .per_question
        .iter()
        .filter(|(_, _, _, full)| full.is_none())
        .map(|(qid, _, _, _)| qid.clone())
        .filter(|qid| student.essay_score(qid).is_none())
        .collect();
    let essay = student.essay_milli();
    let theory_raw = (g.auto_milli + essay).min(g.max_milli);
    if !session.practical.enabled {
        return StudentGrade {
            auto_milli: g.auto_milli,
            essay_milli: essay,
            theory_scaled_milli: theory_raw,
            practical_auto_milli: 0,
            practical_manual_milli: None,
            practical_final_milli: 0,
            practical_pending: 0,
            total_milli: theory_raw,
            max_milli: g.max_milli,
            pending_qids: pending,
        };
    }
    let theory_scaled = if g.max_milli > 0 {
        ((theory_raw as i128 * session.practical.theory_points_milli as i128
            + (g.max_milli as i128 / 2))
            / g.max_milli as i128) as i64
    } else {
        0
    };
    let practical_auto = student
        .practical_evaluation
        .as_ref()
        .map(|e| e.auto_milli)
        .unwrap_or(0);
    let mut manual_total = 0i64;
    let mut provisional = 0i64;
    let mut practical_pending = 0usize;
    for criterion in &session.practical.criteria {
        if let Some((points, _)) = student.practical_score(&criterion.id) {
            manual_total += points;
            provisional += points;
        } else {
            practical_pending += 1;
            let auto = student
                .practical_evaluation
                .as_ref()
                .and_then(|e| {
                    e.auto_by_criterion
                        .iter()
                        .find(|(id, _)| id == &criterion.id)
                        .map(|(_, p)| *p)
                })
                .unwrap_or(0);
            provisional += auto;
        }
    }
    let practical_manual = if practical_pending == 0 {
        Some(manual_total)
    } else {
        None
    };
    let practical_final = practical_manual.unwrap_or(provisional);
    let max_milli =
        session.practical.theory_points_milli + session.practical.practical_points_milli;
    StudentGrade {
        auto_milli: g.auto_milli,
        essay_milli: essay,
        theory_scaled_milli: theory_scaled,
        practical_auto_milli: practical_auto,
        practical_manual_milli: practical_manual,
        practical_final_milli: practical_final,
        practical_pending,
        total_milli: (theory_scaled + practical_final).min(max_milli),
        max_milli,
        pending_qids: pending,
    }
}

struct Inner {
    data_dir: PathBuf,
    exams: Vec<Exam>,
    /// Nhãn/mức độ/nguồn gốc từng bộ đề (đợt 4, file phụ .meta).
    meta: HashMap<String, ExamMeta>,
    /// Lịch sử sử dụng đề/ca thi (đợt 4, exam_usage.txt).
    usage: Vec<UsageRecord>,
    session: Option<Session>,
    archived_sessions: Vec<Session>,
    /// Một luồng đang phát lệnh thu bài hết giờ (chỉ bộ nhớ): chặn
    /// luồng nền và các đường khác phát trùng cùng một đợt. Cờ bền
    /// vững nằm ở `Session::expire_broadcast_pending`.
    expire_broadcast_in_flight: bool,
    /// (ca, máy, loại thu) đã nhận quyền phát lệnh thu hết giờ: luồng
    /// nền và đường kết nối lại không gửi đúp, gửi lỗi thì nhả quyền.
    expire_collect_claimed: std::collections::HashSet<(String, String, String)>,
    /// Báo cáo dò sẵn sàng gần nhất theo máy (đợt 2, chỉ bộ nhớ).
    probes: HashMap<String, ProbeReport>,
    /// Lắp ráp đoạn file thực hành đang nhận: (ca, máy, transfer) ->
    /// file. Gắn ca để lượt thu còn sót của ca/phòng cũ không lẫn vào
    /// ca mới trên máy trùng mã.
    practical_transfers: HashMap<(String, String, String), HashMap<String, PracticalAssembly>>,
}

#[derive(Debug, Clone)]
struct PracticalAssembly {
    total_size: u64,
    sha256_hex: String,
    /// File tạm trên đĩa giáo viên; không giữ nội dung file trong RAM.
    path: PathBuf,
    /// Khoảng byte đã nhận, đã hợp nhất và sắp xếp.
    ranges: Vec<(u64, u64)>,
    updated_unix: i64,
}

fn safe_path_component(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "hoc_sinh".into()
    } else {
        cleaned
    }
}

fn hash_file(path: &Path) -> Result<(u64, String), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("Không mở được {} để kiểm chứng: {e}", path.display()))?;
    let mut hasher = qlpm_common::crypto::Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Không đọc được {} để kiểm chứng: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, hex_encode(&hasher.finalize())))
}

fn ranges_complete(ranges: &[(u64, u64)], total: u64) -> bool {
    total == 0 || (ranges.len() == 1 && ranges[0] == (0, total))
}

fn add_range(ranges: &mut Vec<(u64, u64)>, start: u64, end: u64) {
    if start >= end {
        return;
    }
    ranges.push((start, end));
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for range in ranges.drain(..) {
        if let Some(last) = merged.last_mut() {
            if range.0 <= last.1 {
                last.1 = last.1.max(range.1);
                continue;
            }
        }
        merged.push(range);
    }
    *ranges = merged;
}

/// Bộ quản lý kiểm tra phía giáo viên. Mọi method tự khóa Mutex nội bộ;
/// bọc `Arc<ExamManager>` để chia sẻ giữa http_api và lan_server.
pub struct ExamManager {
    inner: Mutex<Inner>,
}

/// Một mục kiểm tra sẵn sàng: (mã, nhãn, trạng thái ok|warn|fail, chi tiết).
type ReadinessCheck = (&'static str, &'static str, &'static str, String);

/// Độ lệch đồng hồ máy học sinh so với máy giáo viên (giây, luôn
/// dương): đồng hồ máy học sinh lúc trả gói dò trừ thời điểm máy giáo
/// viên nhận gói đó. `received_unix` chưa được đóng dấu (0, chỉ xảy
/// ra khi dựng báo cáo trong kiểm thử) thì tạm lấy `now`.
fn clock_skew_secs(probe: &ProbeReport, now: i64) -> i64 {
    let received = if probe.received_unix > 0 {
        probe.received_unix
    } else {
        now
    };
    (probe.clock_unix - received).abs()
}

/// Kiểm tra sẵn sàng chi tiết một máy (đợt 2): kết nối, phiên bản/khả
/// năng, nhận đề/ảnh, khóa, danh tính, đồng hồ. `session`/`student` có
/// khi ca đang chạy; trước khi phát đề truyền `exam` sắp phát.
#[allow(clippy::too_many_arguments)]
fn readiness_checks(
    exam: Option<&Exam>,
    practical: Option<&PracticalConfig>,
    session: Option<&Session>,
    student: Option<&StudentState>,
    station: Option<&StationInfo>,
    probe: Option<&ProbeReport>,
    now: i64,
) -> Vec<ReadinessCheck> {
    let mut checks: Vec<ReadinessCheck> = Vec::new();
    let online = station.map(|st| st.online).unwrap_or(false);
    // 1. Kết nối.
    match station {
        None => checks.push((
            "connection",
            "Kết nối",
            "fail",
            "Máy chưa kết nối tới máy giáo viên (chưa bật máy, chưa vào đúng phòng hoặc agent chưa chạy).".into(),
        )),
        Some(st) if !st.online => checks.push((
            "connection",
            "Kết nối",
            "fail",
            "Máy đang ngoại tuyến.".into(),
        )),
        Some(st) => {
            let stale = st
                .last_seen_unix
                .map(|t| now - t > 45)
                .unwrap_or(false);
            if stale {
                checks.push((
                    "connection",
                    "Kết nối",
                    "warn",
                    format!(
                        "Máy có kết nối nhưng {} giây chưa có tín hiệu mới.",
                        now - st.last_seen_unix.unwrap_or(now)
                    ),
                ));
            } else {
                checks.push((
                    "connection",
                    "Kết nối",
                    "ok",
                    format!("Đang kết nối ({})", st.hostname),
                ));
            }
        }
    }
    // 2. Phiên bản / khả năng kiểm tra.
    let needs_v2 = exam.map(exam_needs_v2).unwrap_or(false);
    match station {
        Some(st) if !st.exam_cap => checks.push((
            "version",
            "Phiên bản",
            "fail",
            format!(
                "Máy còn bản {} chưa hỗ trợ kiểm tra trên máy, cần cập nhật máy học sinh.",
                if st.version.is_empty() { "cũ" } else { &st.version }
            ),
        )),
        Some(st) if needs_v2 && !st.exam_v2_cap => checks.push((
            "version",
            "Phiên bản",
            "fail",
            format!(
                "Đề có câu nhiều đáp án/ghép nối/nhóm/ảnh (đợt 2) nhưng máy còn bản {} chưa hỗ trợ, cần cập nhật lên v1.5.0.",
                st.version
            ),
        )),
        Some(st)
            if practical.map(|c| c.enabled).unwrap_or(false) && !st.exam_v3_cap =>
        {
            checks.push((
                "version",
                "Phiên bản",
                "fail",
                format!(
                    "Ca có thi thực hành hỗn hợp (đợt 3) nhưng máy còn bản {} chưa hỗ trợ, cần cập nhật lên v1.6.0.",
                    st.version
                ),
            ))
        }
        Some(st) => checks.push((
            "version",
            "Phiên bản",
            "ok",
            if st.exam_v2_cap || version_at_least(&st.version, (1, 5, 0)) {
                format!("Bản {} hỗ trợ kiểm tra đợt 2", st.version)
            } else {
                format!(
                    "Bản {} hỗ trợ đề đợt 1 (đề này không dùng tính năng đợt 2)",
                    st.version
                )
            },
        )),
        None => checks.push((
            "version",
            "Phiên bản",
            "fail",
            "Chưa biết phiên bản vì máy chưa kết nối.".into(),
        )),
    }
    // WebView2 (chỉ biết qua gói dò đợt 2).
    if let Some(probe) = probe {
        if probe.webview_ok {
            checks.push((
                "webview",
                "Cửa sổ làm bài",
                "ok",
                "Có Microsoft Edge WebView2 Runtime".into(),
            ));
        } else {
            checks.push((
                "webview",
                "Cửa sổ làm bài",
                "fail",
                "Máy thiếu Microsoft Edge WebView2 Runtime nên chưa mở được cửa sổ làm bài. Thầy cài WebView2 Runtime rồi thử lại.".into(),
            ));
        }
    }
    // 3. Nhận đề / ảnh.
    let image_count = exam.map(|e| e.images.len()).unwrap_or(0);
    match (session, student) {
        (Some(session), Some(student)) => {
            let probe_ok = probe
                .map(|pr| {
                    pr.exam_active
                        && pr.session_id == session.id
                        && pr.payload_images as usize == image_count
                })
                .unwrap_or(false);
            if student.submitted {
                checks.push((
                    "payload",
                    "Nhận đề/ảnh",
                    "ok",
                    "Đã nộp bài, máy giáo viên đã chốt bài.".into(),
                ));
            } else if probe_ok {
                checks.push((
                    "payload",
                    "Nhận đề/ảnh",
                    "ok",
                    format!(
                        "Đã nhận đề kèm {image_count} ảnh ({} KB)",
                        probe.map(|pr| pr.payload_image_bytes / 1024).unwrap_or(0)
                    ),
                ));
            } else if student.seq > 0 || student.last_seen_unix.is_some() {
                checks.push((
                    "payload",
                    "Nhận đề/ảnh",
                    "ok",
                    format!(
                        "Đã nhận đề và gửi bản lưu về ({} câu đã làm)",
                        student.answered_count()
                    ),
                ));
            } else {
                checks.push((
                    "payload",
                    "Nhận đề/ảnh",
                    "fail",
                    "Chưa nhận được đề hoặc chưa gửi bản lưu đầu tiên về máy giáo viên.".into(),
                ));
            }
        }
        _ => {
            // Trước khi phát: kiểm tra gói đề vừa trần gửi và ảnh hợp lệ.
            match exam {
                Some(exam) => {
                    let payload_len = student_payload_json(exam, 1, &[]).len();
                    if payload_len > 2 * 1024 * 1024 {
                        checks.push((
                            "payload",
                            "Nhận đề/ảnh",
                            "fail",
                            format!(
                                "Gói đề {} KB vượt trần gửi 2048 KB, thầy giảm ảnh/nội dung đề.",
                                payload_len / 1024
                            ),
                        ));
                    } else {
                        checks.push((
                            "payload",
                            "Nhận đề/ảnh",
                            "ok",
                            format!(
                                "Đề {} câu, {} ảnh, gói gửi {} KB — sẽ gửi khi phát đề",
                                exam.questions.len(),
                                image_count,
                                payload_len / 1024
                            ),
                        ));
                    }
                }
                None => checks.push((
                    "payload",
                    "Nhận đề/ảnh",
                    "warn",
                    "Chưa chọn bộ đề để kiểm tra gói đề/ảnh.".into(),
                )),
            }
        }
    }
    // 4. Khóa.
    let screen_locked = probe
        .map(|pr| pr.screen_locked)
        .unwrap_or_else(|| station.map(|st| st.locked).unwrap_or(false));
    let internet_locked = probe
        .map(|pr| pr.internet_locked)
        .unwrap_or_else(|| station.map(|st| st.internet_lock).unwrap_or(false));
    let usb_error = station.map(|st| st.usb_lock_error.as_str()).unwrap_or("");
    if screen_locked {
        checks.push((
            "locks",
            "Khóa",
            "fail",
            "Màn hình máy học sinh đang bị khóa, thầy mở khóa màn hình trước khi phát đề.".into(),
        ));
    } else if let Some(session) = session {
        if session.lock_internet && !internet_locked && online {
            checks.push((
                "locks",
                "Khóa",
                "fail",
                "Ca yêu cầu khóa Internet nhưng máy này chưa khóa được Internet.".into(),
            ));
        } else if !usb_error.is_empty() {
            checks.push((
                "locks",
                "Khóa",
                "warn",
                format!("Khóa USB có cảnh báo: {usb_error}"),
            ));
        } else {
            checks.push((
                "locks",
                "Khóa",
                "ok",
                if session.lock_internet {
                    "Đã khóa Internet, màn hình không bị khóa".into()
                } else {
                    "Màn hình không bị khóa (ca không khóa Internet)".into()
                },
            ));
        }
    } else if !usb_error.is_empty() {
        checks.push((
            "locks",
            "Khóa",
            "warn",
            format!("Khóa USB có cảnh báo: {usb_error}"),
        ));
    } else {
        checks.push((
            "locks",
            "Khóa",
            "ok",
            "Màn hình không bị khóa; khóa Internet sẽ áp khi phát đề nếu thầy bật".into(),
        ));
    }
    // 5. Danh tính.
    match (station, probe) {
        (Some(st), Some(pr))
            if !pr.hostname.is_empty() && !st.hostname.is_empty() && pr.hostname != st.hostname =>
        {
            checks.push((
                "identity",
                "Danh tính máy",
                "fail",
                format!(
                    "Tên máy không khớp: kết nối là {} nhưng gói dò báo {} (có thể trùng mã máy).",
                    st.hostname, pr.hostname
                ),
            ));
        }
        (Some(st), _) => checks.push((
            "identity",
            "Danh tính máy",
            "ok",
            format!(
                "Máy {} · tài khoản {}",
                st.machine_id,
                if st.user_name.is_empty() {
                    "(chưa rõ)"
                } else {
                    &st.user_name
                }
            ),
        )),
        _ => checks.push((
            "identity",
            "Danh tính máy",
            "fail",
            "Chưa xác định được máy vì chưa kết nối.".into(),
        )),
    }
    // 5b. Thực hành hỗn hợp.
    if let Some(config) = practical.filter(|c| c.enabled) {
        let apps = config
            .allowed_apps
            .iter()
            .map(|code| qlpm_common::practical::practical_app_label(code).unwrap_or(code.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        let folder_detail = session
            .map(|s| format!(" Thư mục ca thi: Desktop\\{}", s.practical_folder))
            .unwrap_or_default();
        let usb_locked = probe
            .map(|pr| pr.usb_locked)
            .unwrap_or_else(|| station.map(|st| st.usb_locked).unwrap_or(false));
        if config.lock_usb && session.is_some() && online && !usb_locked {
            checks.push((
                "practical",
                "Thực hành",
                "fail",
                format!(
                    "Ca yêu cầu khóa USB nhưng máy chưa khóa được USB. Ứng dụng được phép: {apps}.{folder_detail}"
                ),
            ));
        } else {
            checks.push((
                "practical",
                "Thực hành",
                "warn",
                format!(
                    "Ứng dụng được phép: {apps}. Máy sẽ kiểm tra ứng dụng đã cài và tạo thư mục riêng khi phát đề; thiếu ứng dụng sẽ báo ngay trên máy giáo viên.{folder_detail}"
                ),
            ));
        }
    }
    // 6. Đồng hồ. Lệch đo tại thời điểm máy giáo viên NHẬN gói dò
    // (`received_unix`), không phải lúc xem readiness (`now`): gói dò
    // còn hạn dùng tới 300 giây, lấy `now` sẽ cộng tuổi gói vào độ
    // lệch và báo fail oan máy đồng hồ đúng chỉ vì thầy xem muộn.
    match probe {
        Some(pr) => {
            let skew = clock_skew_secs(pr, now);
            if skew > 120 {
                checks.push((
                    "clock",
                    "Đồng hồ",
                    "fail",
                    format!(
                        "Đồng hồ máy học sinh lệch {skew} giây so với máy giáo viên, thầy chỉnh lại giờ máy này."
                    ),
                ));
            } else {
                checks.push((
                    "clock",
                    "Đồng hồ",
                    "ok",
                    format!("Lệch {skew} giây so với máy giáo viên"),
                ));
            }
        }
        None => {
            let v2 = station.map(|st| st.exam_v2_cap).unwrap_or(false);
            checks.push((
                "clock",
                "Đồng hồ",
                if v2 && online { "fail" } else { "warn" },
                if v2 && online {
                    "Máy chưa trả lời gói dò sẵn sàng nên chưa kiểm tra được đồng hồ/WebView2."
                        .into()
                } else {
                    "Máy bản cũ chưa hỗ trợ dò đồng hồ (thời gian vẫn theo đồng hồ máy giáo viên)."
                        .into()
                },
            ));
        }
    }
    checks
}

fn checks_json(checks: &[ReadinessCheck]) -> String {
    checks
        .iter()
        .map(|(key, label, status, detail)| {
            format!(
                "{{\"key\":{},\"label\":{},\"status\":{},\"detail\":{}}}",
                jstr(key),
                jstr(label),
                jstr(status),
                jstr(detail)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn checks_ready(checks: &[ReadinessCheck]) -> bool {
    !checks.iter().any(|(_, _, status, _)| *status == "fail")
}

/// Gợi ý chọn tên từ điểm danh đầu tiết: tên điểm danh dạng
/// "Họ tên (Lớp)" khớp duy nhất một học sinh có mặt (gấp dấu, không
/// phân biệt hoa thường) và lớp điểm danh (nếu có) khớp lớp của ca.
/// Khớp nhiều tên trùng họ tên hoặc đã gắn máy khác thì không gợi ý
/// để tránh chọn nhầm người; học sinh vẫn tự chọn trong danh sách.
fn lobby_suggested_student_id(
    session: &Session,
    machine_id: &str,
    stations: &[StationInfo],
) -> String {
    let Some(station) = stations.iter().find(|st| st.machine_id == machine_id) else {
        return String::new();
    };
    let raw = station.checkin_name.trim();
    if raw.is_empty() {
        return String::new();
    }
    let (name_part, class_part) = match raw.rsplit_once('(') {
        Some((name, rest)) if rest.trim_end().ends_with(')') => {
            (name.trim(), rest.trim_end().trim_end_matches(')').trim())
        }
        _ => (raw, ""),
    };
    if !class_part.is_empty() && fold_vn_name(class_part) != fold_vn_name(&session.class_name) {
        return String::new();
    }
    let folded = fold_vn_name(name_part);
    if folded.is_empty() {
        return String::new();
    }
    let matches: Vec<&StudentState> = session
        .roster
        .iter()
        .filter(|st| {
            !st.is_absent_or_exempt()
                && (st.machine_id.trim().is_empty() || st.machine_id == machine_id)
                && (fold_vn_name(&st.name) == folded || fold_vn_name(&st.student_id) == folded)
        })
        .collect();
    if matches.len() == 1 {
        matches[0].student_id.clone()
    } else {
        String::new()
    }
}

/// JSON trạng thái phòng chờ riêng cho một máy học sinh. Tên đã gắn
/// máy khác hiện "đã có máy số X" và không bấm được; vắng/miễn thi
/// hiện rõ và không bấm được; máy này đã xác nhận/gán trước thì
/// payload mang danh tính đó để hiện màn xác nhận/chờ bắt đầu.
fn lobby_payload_json(session: &Session, machine_id: &str, stations: &[StationInfo]) -> String {
    let machine_number_of = |id: &str| -> String {
        stations
            .iter()
            .find(|st| st.machine_id == id)
            .map(|st| st.machine_number.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.to_string())
    };
    let own = session
        .roster
        .iter()
        .find(|st| st.machine_id == machine_id && !st.is_absent_or_exempt());
    let confirmed_json = match own.filter(|st| st.identity_confirmed) {
        Some(st) => format!(
            "{{\"student_id\":{},\"name\":{}}}",
            jstr(&st.student_id),
            jstr(&st.name)
        ),
        None => "null".to_string(),
    };
    let assigned_json = match own.filter(|st| !st.identity_confirmed) {
        Some(st) => format!(
            "{{\"student_id\":{},\"name\":{},\"source\":{}}}",
            jstr(&st.student_id),
            jstr(&st.name),
            jstr(&st.identity_source)
        ),
        None => "null".to_string(),
    };
    let present = session
        .roster
        .iter()
        .filter(|st| !st.is_absent_or_exempt())
        .count();
    let confirmed = session
        .roster
        .iter()
        .filter(|st| !st.is_absent_or_exempt() && st.identity_confirmed)
        .count();
    let students: Vec<String> = session
        .roster
        .iter()
        .map(|st| {
            let status = identity_status(st);
            let selectable = status == "unclaimed"
                || (st.machine_id == machine_id && !st.identity_confirmed);
            let taken_number = if st.machine_id.trim().is_empty() {
                String::new()
            } else {
                machine_number_of(&st.machine_id)
            };
            format!(
                "{{\"student_id\":{},\"name\":{},\"attendance_status\":{},\"status\":{},\"selectable\":{},\"taken_machine_number\":{},\"mine\":{}}}",
                jstr(&st.student_id),
                jstr(&st.name),
                jstr(&st.attendance_status),
                jstr(status),
                selectable,
                jstr(&taken_number),
                st.machine_id == machine_id && !st.machine_id.trim().is_empty()
            )
        })
        .collect();
    format!(
        "{{\"session_id\":{},\"title\":{},\"class_name\":{},\"duration_mins\":{},\"machine_id\":{},\"machine_number\":{},\"suggested_student_id\":{},\"confirmed\":{},\"assigned\":{},\"present_count\":{},\"confirmed_count\":{},\"students\":[{}]}}",
        jstr(&session.id),
        jstr(&session.exam.title),
        jstr(&session.class_name),
        session.duration_mins,
        jstr(machine_id),
        jstr(&machine_number_of(machine_id)),
        jstr(&lobby_suggested_student_id(session, machine_id, stations)),
        confirmed_json,
        assigned_json,
        present,
        confirmed,
        students.join(",")
    )
}

/// Kiểm tra ca chờ đủ điều kiện bắt đầu đồng loạt: mọi học sinh có
/// mặt đã gắn đúng một máy (không trùng), vắng/miễn thi không giữ
/// máy; khi bắt đầu từ phòng chờ thì phải đã xác nhận danh tính trên
/// máy (gán trước/chuyển máy chưa xác nhận bị chặn, nêu tên rõ).
fn validate_waiting_start(session: &Session, require_confirmed: bool) -> Result<(), String> {
    let mut seen_machines = HashSet::new();
    let mut problems: Vec<String> = Vec::new();
    for student in &session.roster {
        if student.is_absent_or_exempt() {
            if !student.machine_id.trim().is_empty() {
                problems.push(format!(
                    "{} đang Vắng/Miễn thi nhưng vẫn giữ máy {}",
                    student.name, student.machine_id
                ));
            }
            continue;
        }
        if student.machine_id.trim().is_empty() {
            problems.push(format!("{} chưa chọn/gán máy", student.name));
            continue;
        }
        if !seen_machines.insert(student.machine_id.clone()) {
            problems.push(format!(
                "máy {} bị gắn cho hai học sinh",
                student.machine_id
            ));
        }
        if require_confirmed && !student.identity_confirmed {
            problems.push(format!(
                "{} đã gán máy {} nhưng chưa xác nhận danh tính trên máy",
                student.name, student.machine_id
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Chưa bắt đầu ca được: {}. Thầy chờ học sinh chọn/xác nhận, gán/chuyển máy, mở khóa chọn nhầm hoặc đánh dấu Vắng/Miễn thi rồi bắt đầu lại.",
            problems.join("; ")
        ))
    }
}

impl ExamManager {
    /// Nạp `data_dir/exams/*.exam` và khôi phục ca thi từ
    /// `data_dir/exam_session.txt` (nếu có). File hỏng bị bỏ qua kèm log,
    /// không làm chương trình không mở được.
    pub fn new(data_dir: PathBuf) -> ExamManager {
        let exams_dir = data_dir.join(EXAMS_DIR);
        let _ = std::fs::create_dir_all(&exams_dir);
        let mut exams = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&exams_dir) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|x| x == "exam").unwrap_or(false))
                .collect();
            paths.sort();
            for path in paths {
                match std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|text| deserialize_exam(&text))
                {
                    Ok(exam) => exams.push(exam),
                    Err(e) => eprintln!("[exam] Bỏ qua bộ đề hỏng {}: {e}", path.display()),
                }
            }
        }
        let session = load_session(&data_dir.join(SESSION_FILE), &exams);
        // Di trú ca cũ sang thư mục nhiều ca, không xóa file gốc.
        if let Some(active) = &session {
            let _ = persist_archived_session(&data_dir, active);
        }
        let mut archived_sessions = load_archived_sessions(&data_dir, &exams);
        if let Some(active) = &session {
            archived_sessions.retain(|x| x.id != active.id);
        }
        let meta = load_all_meta(&data_dir, &exams);
        let usage = load_usage(&data_dir);
        ExamManager {
            inner: Mutex::new(Inner {
                data_dir,
                exams,
                meta,
                usage,
                session,
                archived_sessions,
                expire_broadcast_in_flight: false,
                expire_collect_claimed: std::collections::HashSet::new(),
                probes: HashMap::new(),
                practical_transfers: HashMap::new(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---------- Bộ đề ----------

    /// `{"ok":true,"exams":[{id,title,subject,grade,question_count,
    /// essay_count,total_milli}]}` theo thứ tự đã nạp/lưu.
    pub fn list_exams_json(&self) -> String {
        let inner = self.lock();
        let rows: Vec<String> = inner
            .exams
            .iter()
            .map(|exam| {
                let total: i64 = exam.questions.iter().map(|q| q.points_milli).sum();
                let essay = exam
                    .questions
                    .iter()
                    .filter(|q| matches!(q.kind, Kind::Essay))
                    .count();
                let meta = inner.meta.get(&exam.id).cloned().unwrap_or_default();
                let uses = inner.usage.iter().filter(|r| r.exam_id == exam.id).count();
                let last_used = inner
                    .usage
                    .iter()
                    .filter(|r| r.exam_id == exam.id)
                    .map(|r| r.started_unix)
                    .max()
                    .unwrap_or(0);
                format!(
                    "{{\"id\":{},\"title\":{},\"subject\":{},\"grade\":{},\
                     \"question_count\":{},\"essay_count\":{},\"total_milli\":{},\
                     \"image_count\":{},\"group_count\":{},\"needs_v2\":{},\
                     \"level\":{},\"tags\":[{}],\"origin\":{},\
                     \"missing_answers\":{},\"uses\":{},\"last_used_unix\":{}}}",
                    jstr(&exam.id),
                    jstr(&exam.title),
                    jstr(&exam.subject),
                    jstr(&exam.grade),
                    exam.questions.len(),
                    essay,
                    total,
                    exam.images.len(),
                    exam.groups.len(),
                    exam_needs_v2(exam),
                    jstr(&meta.level),
                    meta.tags
                        .iter()
                        .map(|t| jstr(t))
                        .collect::<Vec<_>>()
                        .join(","),
                    jstr(&meta.origin),
                    exam_missing_answers(exam),
                    uses,
                    last_used
                )
            })
            .collect();
        format!("{{\"ok\":true,\"exams\":[{}]}}", rows.join(","))
    }

    /// Phân tích thử văn bản đề (chưa lưu): `{ok,errors,questions:[{id,kind,
    /// text,options,correct,points,points_milli}]}`. `ok=false` khi parse
    /// lỗi hoặc `validate_exam` còn lỗi; câu hỏi vẫn trả về nếu parse được
    /// để giáo viên nhìn thấy chỗ sai.
    pub fn parse_preview_json(
        &self,
        title: &str,
        subject: &str,
        grade_level: &str,
        text: &str,
        images: Vec<ExamImage>,
    ) -> String {
        match parse_exam_text_with_images("preview", title, subject, grade_level, text, images) {
            Err(errors) => format!(
                "{{\"ok\":false,\"errors\":[{}],\"questions\":[]}}",
                errors.iter().map(|e| jstr(e)).collect::<Vec<_>>().join(",")
            ),
            Ok(exam) => {
                let errors = validate_exam(&exam);
                let questions: Vec<String> = exam
                    .questions
                    .iter()
                    .map(|q| {
                        format!(
                            "{{\"id\":{},\"kind\":{},\"text\":{},\"options\":[{}],\
                             \"right_options\":[{}],\"group_id\":{},\"section_id\":{},\
                             \"correct\":[{}],\"points\":{},\"points_milli\":{}}}",
                            jstr(&q.id),
                            jstr(kind_str(&q.kind)),
                            jstr(&q.text),
                            q.options
                                .iter()
                                .map(|(oid, otext)| {
                                    format!("{{\"id\":{},\"text\":{}}}", jstr(oid), jstr(otext))
                                })
                                .collect::<Vec<_>>()
                                .join(","),
                            q.right_options
                                .iter()
                                .map(|(oid, otext)| {
                                    format!("{{\"id\":{},\"text\":{}}}", jstr(oid), jstr(otext))
                                })
                                .collect::<Vec<_>>()
                                .join(","),
                            jstr(&q.group_id),
                            jstr(&q.section_id),
                            q.correct
                                .iter()
                                .map(|c| jstr(c))
                                .collect::<Vec<_>>()
                                .join(","),
                            milli_json(q.points_milli),
                            q.points_milli
                        )
                    })
                    .collect();
                let groups: Vec<String> = exam
                    .groups
                    .iter()
                    .map(|g| format!("{{\"id\":{},\"text\":{}}}", jstr(&g.id), jstr(&g.text)))
                    .collect();
                let images: Vec<String> = exam
                    .images
                    .iter()
                    .map(|img| {
                        format!(
                            "{{\"id\":{},\"mime\":{},\"data_b64\":{}}}",
                            jstr(&img.id),
                            jstr(&img.mime),
                            jstr(&img.data_b64)
                        )
                    })
                    .collect();
                let sections: Vec<String> = exam
                    .sections
                    .iter()
                    .map(|x| {
                        format!(
                            "{{\"id\":{},\"title\":{},\"points_milli\":{}}}",
                            jstr(&x.id),
                            jstr(&x.title),
                            x.points_milli
                        )
                    })
                    .collect();
                format!(
                    "{{\"ok\":{},\"errors\":[{}],\"questions\":[{}],\"sections\":[{}],\
                     \"groups\":[{}],\"images\":[{}],\"needs_v2\":{}}}",
                    errors.is_empty(),
                    errors.iter().map(|e| jstr(e)).collect::<Vec<_>>().join(","),
                    questions.join(","),
                    sections.join(","),
                    groups.join(","),
                    images.join(","),
                    exam_needs_v2(&exam)
                )
            }
        }
    }

    /// Lưu một bộ đề mới (id tự sinh) vào `exams/<id>.exam`, trả id.
    /// Đề còn lỗi validate thì không lưu.
    pub fn save_exam(
        &self,
        title: &str,
        subject: &str,
        grade_level: &str,
        text: &str,
        images: Vec<ExamImage>,
    ) -> Result<String, String> {
        self.save_exam_with_meta(title, subject, grade_level, "", &[], text, images)
    }

    /// Xóa bộ đề đã lưu. Ca thi đang chạy dùng bản chụp riêng nên không bị
    /// ảnh hưởng.
    pub fn delete_exam(&self, id: &str) -> Result<(), String> {
        let mut inner = self.lock();
        let pos = inner
            .exams
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| "Không tìm thấy bộ đề này (có thể đã bị xóa).".to_string())?;
        // Id do chương trình sinh; vẫn chặn ký tự đường dẫn để file ngoài
        // thư mục exams không bao giờ bị chạm tới.
        if id.contains(['/', '\\']) || id.contains("..") {
            return Err("Mã bộ đề không hợp lệ.".to_string());
        }
        let path = inner.data_dir.join(EXAMS_DIR).join(format!("{id}.exam"));
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Không xóa được file bộ đề: {e}")),
        }
        inner.exams.remove(pos);
        inner.meta.remove(id);
        let _ = std::fs::remove_file(meta_path(&inner.data_dir, id));
        Ok(())
    }

    // ---------- Ca thi ----------

    /// Tạo ca thi mới và khóa danh sách lớp. `roster` là
    /// `(student_id, name, machine_id)` đúng thứ tự giáo viên nhập; mỗi
    /// học sinh được một seed xáo trộn riêng. Lỗi khi: đang có ca chưa kết
    /// thúc, trùng máy, trùng học sinh, thiếu máy/tên, thời gian không hợp
    /// lệ. Trả `session_id`.
    pub fn create_session(
        &self,
        exam_id: &str,
        class_name: &str,
        duration_mins: u32,
        show_score: bool,
        lock_internet: bool,
        roster: Vec<(String, String, String)>,
    ) -> Result<String, String> {
        self.create_session_with_practical_in_room(
            "",
            exam_id,
            class_name,
            duration_mins,
            show_score,
            lock_internet,
            roster,
            PracticalConfig::default(),
            Vec::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_session_with_practical(
        &self,
        exam_id: &str,
        class_name: &str,
        duration_mins: u32,
        show_score: bool,
        lock_internet: bool,
        roster: Vec<(String, String, String)>,
        practical: PracticalConfig,
        starter_data: Vec<PracticalFileData>,
    ) -> Result<String, String> {
        self.create_session_with_practical_in_room(
            "",
            exam_id,
            class_name,
            duration_mins,
            show_score,
            lock_internet,
            roster,
            practical,
            starter_data,
        )
    }

    /// Tạo ca thi gắn với phòng máy đang phục vụ. Đường sản xuất
    /// (HTTP phát đề) luôn truyền tên phòng hiện tại; bản không phòng
    /// ở trên chỉ giữ cho kiểm thử/khôi phục ca cũ.
    #[allow(clippy::too_many_arguments)]
    pub fn create_session_with_practical_in_room(
        &self,
        room_name: &str,
        exam_id: &str,
        class_name: &str,
        duration_mins: u32,
        show_score: bool,
        lock_internet: bool,
        roster: Vec<(String, String, String)>,
        practical: PracticalConfig,
        starter_data: Vec<PracticalFileData>,
    ) -> Result<String, String> {
        self.create_session_impl(
            room_name,
            exam_id,
            class_name,
            duration_mins,
            show_score,
            lock_internet,
            roster
                .into_iter()
                .map(|(a, b, c)| (a, b, c, "present".to_string()))
                .collect(),
            practical,
            starter_data,
            false,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn create_session_with_attendance_in_room(
        &self,
        room_name: &str,
        exam_id: &str,
        class_name: &str,
        duration_mins: u32,
        show_score: bool,
        lock_internet: bool,
        roster: Vec<(String, String, String, String)>,
        practical: PracticalConfig,
        starter_data: Vec<PracticalFileData>,
        waiting: bool,
    ) -> Result<String, String> {
        self.create_session_impl(
            room_name,
            exam_id,
            class_name,
            duration_mins,
            show_score,
            lock_internet,
            roster,
            practical,
            starter_data,
            waiting,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn create_session_impl(
        &self,
        room_name: &str,
        exam_id: &str,
        class_name: &str,
        duration_mins: u32,
        show_score: bool,
        lock_internet: bool,
        roster: Vec<(String, String, String, String)>,
        mut practical: PracticalConfig,
        starter_data: Vec<PracticalFileData>,
        waiting: bool,
    ) -> Result<String, String> {
        if duration_mins == 0 || duration_mins > MAX_DURATION_MINS {
            return Err(format!(
                "Thời gian làm bài phải từ 1 đến {MAX_DURATION_MINS} phút."
            ));
        }
        if class_name.trim().is_empty() {
            return Err("Thầy nhập tên lớp trước khi phát đề.".to_string());
        }
        if roster.is_empty() {
            return Err("Danh sách lớp đang trống, chưa phát đề được.".to_string());
        }
        let mut seen_machines = HashSet::new();
        let mut seen_students = HashSet::new();
        for (student_id, name, machine_id, attendance) in &roster {
            if student_id.trim().is_empty() || name.trim().is_empty() {
                return Err("Danh sách lớp có dòng thiếu mã hoặc họ tên học sinh.".to_string());
            }
            if !matches!(attendance.as_str(), "present" | "absent" | "exempt") {
                return Err(format!(
                    "Trạng thái của {name} không hợp lệ (present/absent/exempt)."
                ));
            }
            if attendance == "present" && !waiting && machine_id.trim().is_empty() {
                return Err(format!(
                    "Học sinh {name} chưa được gán máy. Thầy gán máy hoặc đánh dấu Vắng/Miễn thi, không cần xóa dòng."
                ));
            }
            if attendance != "present" && !machine_id.trim().is_empty() {
                return Err(format!("Học sinh {name} đang Vắng/Miễn thi nhưng vẫn gán máy {machine_id}. Thầy bỏ gán máy cho dòng này."));
            }
            if attendance == "present"
                && !machine_id.trim().is_empty()
                && !seen_machines.insert(machine_id.clone())
            {
                return Err(format!(
                    "Máy {machine_id} bị gán cho hai học sinh. Mỗi máy chỉ một học sinh trong ca thi."
                ));
            }
            if !seen_students.insert(student_id.clone()) {
                return Err(format!(
                    "Mã học sinh {student_id} xuất hiện hai lần trong danh sách lớp."
                ));
            }
        }
        if practical.enabled {
            // Chuẩn hóa đường dẫn một lần tại máy giáo viên.
            for file in &mut practical.required_files {
                file.relative_path = normalize_relative_path(&file.relative_path)?;
            }
            for check in &mut practical.checks {
                check.relative_path = normalize_relative_path(&check.relative_path)?;
            }
            let mut starter_meta = Vec::new();
            for file in &starter_data {
                let relative_path = normalize_relative_path(&file.relative_path)?;
                starter_meta.push(qlpm_common::practical::StarterFileMeta {
                    relative_path,
                    size: file.data.len() as u64,
                    sha256_hex: file.sha256_hex(),
                });
            }
            practical.starter_files = starter_meta;
            let errors = validate_practical_config(&practical);
            if !errors.is_empty() {
                return Err(errors.join("\n"));
            }
        }
        let mut inner = self.lock();
        expire_locked(&mut inner);
        if let Some(session) = &inner.session {
            if session.lobby_open {
                return Err(format!(
                    "Phòng chờ ca lớp {} đang mở. Thầy đóng phòng chờ hoặc bắt đầu ca đó trước khi tạo ca mới.",
                    session.class_name
                ));
            }
            let active = matches!(
                session.state,
                SessionState::Running | SessionState::Paused | SessionState::Closing
            );
            if active && !waiting && session.matches_room(room_name) {
                return Err(format!("Phòng này đang có ca lớp {} chưa kết thúc. Thầy kết thúc/thu bài ca đó trước khi mở ca mới trong cùng phòng; ca cũ đã thu sẽ được lưu riêng, không bị ghi đè.",session.class_name));
            }
            if active && !waiting {
                return Err(format!("Đang có ca lớp {} ở phòng {} chưa kết thúc. Thầy kết thúc ca đó hoặc tạo ca chờ mở, không mở hai ca chạy cùng lúc.",session.class_name,session.room_name));
            }
        }
        // Lưu trữ ca hiện tại trước khi chuyển ca đang chọn.
        if let Some(old) = inner.session.clone() {
            persist_archived_session(&inner.data_dir, &old)?;
            inner.archived_sessions.retain(|x| x.id != old.id);
            inner.archived_sessions.push(old);
        }
        let exam = inner
            .exams
            .iter()
            .find(|e| e.id == exam_id)
            .cloned()
            .ok_or_else(|| {
                "Không tìm thấy bộ đề đã chọn. Thầy tải lại danh sách đề.".to_string()
            })?;
        // Đề nháp không kèm đáp án (nhập từ gói chia sẻ) hoặc đề hỏng
        // không được phát thi.
        let exam_errors = validate_exam(&exam);
        if !exam_errors.is_empty() {
            return Err(format!(
                "Bộ đề “{}” chưa phát thi được:\n{}",
                exam.title,
                exam_errors.join("\n")
            ));
        }
        let now = now_unix();
        let session_id = new_id("session");
        let practical_folder = if practical.enabled {
            let class_part: String = class_name
                .trim()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect();
            let suffix = session_id
                .rsplit('-')
                .next()
                .unwrap_or("ca")
                .chars()
                .take(8)
                .collect::<String>();
            format!("ThiThucHanh_{class_part}_{suffix}")
        } else {
            String::new()
        };
        let session = Session {
            id: session_id,
            room_name: room_name.trim().to_string(),
            expire_broadcast_pending: false,
            exam,
            class_name: class_name.trim().to_string(),
            duration_mins,
            started_unix: if waiting { 0 } else { now },
            ends_unix: if waiting {
                0
            } else {
                now + duration_mins as i64 * 60
            },
            show_score,
            lock_internet,
            state: if waiting {
                SessionState::Waiting
            } else {
                SessionState::Running
            },
            paused_remaining_secs: 0,
            key_history: Vec::new(),
            roster: roster
                .into_iter()
                .map(
                    |(student_id, name, machine_id, attendance_status)| StudentState {
                        student_id,
                        name,
                        identity_source: if attendance_status != "present"
                            || machine_id.trim().is_empty()
                        {
                            String::new()
                        } else if waiting {
                            "preassigned".to_string()
                        } else {
                            "teacher".to_string()
                        },
                        // Phát đề trực tiếp (không phòng chờ) coi như
                        // giáo viên đã chốt danh tính theo gán máy;
                        // ca chờ gán trước vẫn cần học sinh xác nhận
                        // trên máy khi phòng chờ mở.
                        identity_confirmed: !waiting
                            && attendance_status == "present"
                            && !machine_id.trim().is_empty(),
                        identity_unix: None,
                        machine_id: if attendance_status == "present" {
                            machine_id
                        } else {
                            String::new()
                        },
                        attendance_status,
                        seed: random_seed(),
                        seq: 0,
                        answers: Vec::new(),
                        submitted: false,
                        submitted_unix: None,
                        focus: 0,
                        last_seen_unix: None,
                        collect_requested: false,
                        essay_scores: Vec::new(),
                        violations: Vec::new(),
                        events: Vec::new(),
                        practical_status: "not_started".to_string(),
                        practical_files: Vec::new(),
                        practical_evaluation: None,
                        practical_scores: Vec::new(),
                        practical_last_unix: None,
                        practical_message: String::new(),
                        practical_warning: String::new(),
                        practical_collect_requested: false,
                    },
                )
                .collect(),
            practical,
            practical_folder,
            starter_data,
            pending_transfer: None,
            lobby_open: false,
            lobby_opened_unix: 0,
            identity_log: Vec::new(),
            journal_watermark: 0,
        };
        let mut session = session;
        if waiting {
            let preassigned: Vec<String> = session
                .roster
                .iter()
                .filter(|st| {
                    !st.is_absent_or_exempt() && !st.machine_id.trim().is_empty()
                })
                .map(|st| {
                    format!(
                        "Giáo viên gán trước {} ({}) vào máy {}; học sinh xác nhận trên máy khi phòng chờ mở.",
                        st.name, st.student_id, st.machine_id
                    )
                })
                .collect();
            for detail in preassigned {
                session.log_identity("preassign", detail);
            }
        }
        let id = session.id.clone();
        // Tạo ca chờ trong lúc ca khác đang chạy: lưu riêng, không
        // chuyển ca đang chọn để không làm mất điều khiển ca đang chạy.
        let keep_current = waiting
            && inner.archived_sessions.iter().any(|x| {
                matches!(
                    x.state,
                    SessionState::Running | SessionState::Paused | SessionState::Closing
                )
            });
        if keep_current {
            persist_archived_session(&inner.data_dir, &session)?;
            // Khôi phục ca đang chạy làm ca đang chọn từ bản lưu trữ.
            let pos = inner
                .archived_sessions
                .iter()
                .position(|x| {
                    matches!(
                        x.state,
                        SessionState::Running | SessionState::Paused | SessionState::Closing
                    )
                })
                .unwrap();
            let current = inner.archived_sessions.remove(pos);
            inner.archived_sessions.push(session);
            persist_session(&inner.data_dir, Some(&current))?;
            inner.session = Some(current);
        } else {
            persist_session(&inner.data_dir, Some(&session))?;
            inner.session = Some(session);
        }
        upsert_usage_locked(&mut inner);
        Ok(id)
    }

    pub fn sessions_json(&self) -> String {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let active_id = inner
            .session
            .as_ref()
            .map(|x| x.id.clone())
            .unwrap_or_default();
        let mut all: Vec<Session> = inner.archived_sessions.clone();
        if let Some(active) = &inner.session {
            all.retain(|x| x.id != active.id);
            all.push(active.clone());
        }
        all.sort_by_key(|x| (x.started_unix, x.id.clone()));
        let rows:Vec<String>=all.iter().map(|x|{
            let submitted=x.roster.iter().filter(|r|r.submitted).count();
            let absent=x.roster.iter().filter(|r|r.attendance_status=="absent").count();
            let exempt=x.roster.iter().filter(|r|r.attendance_status=="exempt").count();
            let pending=x.roster.iter().map(|r|grade_student(x,r).pending_qids.len()).sum::<usize>();
            format!("{{\"id\":{},\"exam_id\":{},\"title\":{},\"class_name\":{},\"room_name\":{},\"state\":{},\"lobby_open\":{},\"started_unix\":{},\"ends_unix\":{},\"duration_mins\":{},\"roster_count\":{},\"submitted\":{},\"absent\":{},\"exempt\":{},\"pending_essay\":{},\"active\":{}}}",
            jstr(&x.id),jstr(&x.exam.id),jstr(&x.exam.title),jstr(&x.class_name),jstr(&x.room_name),jstr(x.state.as_str()),x.lobby_open,x.started_unix,x.ends_unix,x.duration_mins,x.roster.len(),submitted,absent,exempt,pending,x.id==active_id)
        }).collect();
        format!("{{\"ok\":true,\"sessions\":[{}]}}", rows.join(","))
    }
    /// Chọn một ca đã lưu làm ca đang xem/chấm; ca chờ mở thì bắt đầu
    /// tính giờ khi `start_waiting=true`. Không chuyển khỏi ca đang
    /// chạy/tạm dừng/đang thu để tránh mất điều khiển giữa giờ.
    pub fn select_session(
        &self,
        session_id: &str,
        start_waiting: bool,
        room_name: &str,
    ) -> Result<bool, String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        if inner
            .session
            .as_ref()
            .map(|x| x.id == session_id)
            .unwrap_or(false)
        {
            let session = inner.session.as_mut().unwrap();
            if session.state == SessionState::Waiting && start_waiting {
                if !session.matches_room(room_name) {
                    return Err(format!("Ca lớp {} thuộc phòng {}, không mở ở phòng {} được. Thầy chuyển đúng phòng của ca rồi mở.", session.class_name, session.room_name, room_name));
                }
                // Phòng chờ đang mở thì chỉ bắt đầu qua cổng phòng
                // chờ (đủ xác nhận danh tính); nút mở ca chờ thường
                // không được vòng qua khóa trùng/xác nhận.
                validate_waiting_start(session, session.lobby_open)?;
                let now = now_unix();
                session.started_unix = now;
                session.ends_unix = now + session.duration_mins as i64 * 60;
                session.state = SessionState::Running;
                if session.lobby_open {
                    session.lobby_open = false;
                    session.log_identity(
                        "lobby_start",
                        "Giáo viên bắt đầu ca đồng loạt từ phòng chờ; mọi học sinh có mặt đã xác nhận danh tính.".to_string(),
                    );
                }
                let clone = session.clone();
                persist_session(&inner.data_dir, Some(&clone))?;
                return Ok(true);
            }
            return Ok(false);
        }
        if let Some(current) = &inner.session {
            if current.lobby_open {
                return Err(format!(
                    "Phòng chờ ca lớp {} đang mở. Thầy đóng phòng chờ hoặc bắt đầu ca đó trước khi chọn ca khác.",
                    current.class_name
                ));
            }
            if matches!(
                current.state,
                SessionState::Running | SessionState::Paused | SessionState::Closing
            ) {
                return Err(format!("Ca lớp {} đang chạy/chưa thu xong. Thầy kết thúc ca đó trước khi chọn ca khác.",current.class_name));
            }
        }
        if start_waiting {
            if let Some(candidate) = inner.archived_sessions.iter().find(|x| x.id == session_id) {
                if candidate.state == SessionState::Waiting {
                    if !candidate.matches_room(room_name) {
                        return Err(format!("Ca lớp {} thuộc phòng {}, không mở ở phòng {} được. Thầy chuyển đúng phòng của ca rồi mở.", candidate.class_name, candidate.room_name, room_name));
                    }
                    validate_waiting_start(candidate, candidate.lobby_open)?;
                }
            }
        }
        let pos = inner
            .archived_sessions
            .iter()
            .position(|x| x.id == session_id)
            .ok_or_else(|| "Không tìm thấy ca thi đã lưu này.".to_string())?;
        let mut selected = inner.archived_sessions.remove(pos);
        if let Some(old) = inner.session.take() {
            persist_archived_session(&inner.data_dir, &old)?;
            inner.archived_sessions.retain(|x| x.id != old.id);
            inner.archived_sessions.push(old);
        }
        let started = selected.state == SessionState::Waiting && start_waiting;
        if started {
            let now = now_unix();
            selected.started_unix = now;
            selected.ends_unix = now + selected.duration_mins as i64 * 60;
            selected.state = SessionState::Running;
            if selected.lobby_open {
                selected.lobby_open = false;
                selected.log_identity(
                    "lobby_start",
                    "Giáo viên bắt đầu ca đồng loạt từ phòng chờ; mọi học sinh có mặt đã xác nhận danh tính.".to_string(),
                );
            }
        }
        persist_session(&inner.data_dir, Some(&selected))?;
        inner.session = Some(selected);
        upsert_usage_locked(&mut inner);
        Ok(started)
    }
    /// Xóa ca chờ/đã kết thúc khỏi danh sách và đĩa. Ca đang chạy,
    /// tạm dừng, đang thu, hết giờ hoặc phòng chờ đang mở không xóa
    /// được để không mất bài giữa giờ.
    pub fn delete_session(&self, session_id: &str) -> Result<(), String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let check = |s: &Session| -> Result<(), String> {
            if s.lobby_open || !matches!(s.state, SessionState::Waiting | SessionState::Finished) {
                return Err(format!("Ca lớp {} đang ở trạng thái {}, chưa xóa được. Thầy chỉ xóa ca chờ mở (đã đóng phòng chờ) hoặc ca đã kết thúc.", s.class_name, s.state.as_str()));
            }
            Ok(())
        };
        if inner
            .session
            .as_ref()
            .map(|s| s.id == session_id)
            .unwrap_or(false)
        {
            check(inner.session.as_ref().unwrap())?;
            inner.session = None;
            persist_session(&inner.data_dir, None)?;
        } else if let Some(pos) = inner
            .archived_sessions
            .iter()
            .position(|s| s.id == session_id)
        {
            check(&inner.archived_sessions[pos])?;
            inner.archived_sessions.remove(pos);
        } else {
            return Err("Không tìm thấy ca thi đã lưu này.".into());
        }
        inner.archived_sessions.retain(|s| s.id != session_id);
        let path = archived_session_path(&inner.data_dir, session_id);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!(
                "Đã bỏ ca khỏi danh sách nhưng không xóa được file ca: {e}"
            )),
        }
    }
    // ---------- Phòng chờ kiểu B (v1.9.0) ----------
    // Giáo viên mở phòng chờ cho ca đang chờ; học sinh ngồi máy tốt
    // bất kỳ tự chọn mã/tên trong danh sách lớp, máy giáo viên khóa
    // trùng (một tên một máy, một máy một tên) ngay trong khóa trạng
    // thái nên hai máy bấm cùng tên một lúc chỉ một máy được nhận.
    // Giáo viên gán máy trước/chuyển máy/mở khóa chọn nhầm/đánh dấu
    // vắng-miễn thi song song; mọi biến cố ghi nhật ký danh tính.

    /// Ca đang chọn có đang mở phòng chờ không (+ mã ca).
    pub fn lobby_state(&self) -> Option<(String, bool)> {
        let inner = self.lock();
        inner.session.as_ref().map(|s| (s.id.clone(), s.lobby_open))
    }

    /// Phòng chờ đang mở ở đúng phòng này không (mọi máy V4 của
    /// phòng đều đang hiện màn chọn tên, kể cả máy chưa gắn tên).
    pub fn lobby_open_in_room(&self, room_name: &str) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| s.lobby_open && s.state == SessionState::Waiting && s.matches_room(room_name))
            .unwrap_or(false)
    }

    /// Mở phòng chờ cho ca chờ đang chọn ở đúng phòng đang phục vụ.
    /// Trả mã ca. Mở lại khi đang mở là idempotent (gửi lại danh sách
    /// cho máy mới kết nối/máy vừa cập nhật).
    pub fn open_lobby(&self, room_name: &str) -> Result<String, String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let session = inner.session.as_mut().ok_or_else(|| {
            "Chưa có ca thi nào. Thầy tạo ca chờ mở ở mục 3 trước nhé.".to_string()
        })?;
        if !session.matches_room(room_name) {
            return Err(format!(
                "Ca lớp {} thuộc phòng {}, không mở phòng chờ ở phòng {} được.",
                session.class_name, session.room_name, room_name
            ));
        }
        if session.state != SessionState::Waiting {
            return Err(format!(
                "Ca lớp {} không ở trạng thái chờ mở nên không mở phòng chờ được.",
                session.class_name
            ));
        }
        if !session.lobby_open {
            session.lobby_open = true;
            session.lobby_opened_unix = now_unix();
            let present = session
                .roster
                .iter()
                .filter(|st| !st.is_absent_or_exempt())
                .count();
            let absent = session
                .roster
                .iter()
                .filter(|st| st.attendance_status == "absent")
                .count();
            let exempt = session
                .roster
                .iter()
                .filter(|st| st.attendance_status == "exempt")
                .count();
            session.log_identity(
                "lobby_open",
                format!(
                    "Giáo viên mở phòng chờ lớp {} ({present} có mặt, {absent} vắng, {exempt} miễn thi). Học sinh tự chọn tên trên máy bất kỳ; tên đã chọn bị khóa, máy khác không chọn trùng được.",
                    session.class_name
                ),
            );
        }
        let id = session.id.clone();
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok(id)
    }

    /// Đóng phòng chờ, giữ nguyên gắn máy/xác nhận đã có (mở lại vẫn
    /// tiếp tục được). Trả mã ca để gửi lệnh đóng màn hình học sinh.
    pub fn close_lobby(&self) -> Result<String, String> {
        let mut inner = self.lock();
        let session = inner
            .session
            .as_mut()
            .ok_or_else(|| "Chưa có ca thi nào.".to_string())?;
        if session.state != SessionState::Waiting || !session.lobby_open {
            return Err("Phòng chờ chưa mở nên không đóng được.".to_string());
        }
        session.lobby_open = false;
        session.log_identity(
            "lobby_close",
            "Giáo viên đóng phòng chờ; gắn máy và xác nhận danh tính đã có được giữ nguyên."
                .to_string(),
        );
        let id = session.id.clone();
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok(id)
    }

    /// Payload phòng chờ riêng cho một máy: lớp, số máy, gợi ý điểm
    /// danh (khớp duy nhất), danh tính đã xác nhận/gán trước cho máy
    /// này, và danh sách lớp kèm trạng thái từng tên. Không chứa đề
    /// hay đáp án. `None` khi phòng chờ chưa mở/khác phòng.
    pub fn lobby_payload_for(
        &self,
        room_name: &str,
        machine_id: &str,
        stations: &[StationInfo],
    ) -> Option<String> {
        let inner = self.lock();
        let session = inner.session.as_ref()?;
        if !session.lobby_open
            || session.state != SessionState::Waiting
            || !session.matches_room(room_name)
        {
            return None;
        }
        Some(lobby_payload_json(session, machine_id, stations))
    }

    /// Học sinh tự chọn danh tính. Toàn bộ kiểm tra + gắn máy diễn ra
    /// trong một lần giữ khóa: hai máy chọn cùng tên đồng thời chỉ
    /// máy tới trước được nhận, máy sau bị từ chối kèm số máy đã giữ
    /// tên. Vắng/miễn thi không chọn được; máy đã gắn tên khác cũng
    /// không chọn thêm được (giáo viên mở khóa/chuyển máy trước).
    pub fn claim_identity(
        &self,
        room_name: &str,
        machine_id: &str,
        session_id: &str,
        student_id: &str,
        stations: &[StationInfo],
    ) -> LobbyClaimOutcome {
        let machine_number = |id: &str| -> String {
            stations
                .iter()
                .find(|st| st.machine_id == id)
                .map(|st| st.machine_number.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| id.to_string())
        };
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let reject = |message: String| LobbyClaimOutcome {
            accepted: false,
            message,
            student_id: student_id.trim().to_string(),
            student_name: String::new(),
        };
        let Some(session) = inner.session.as_mut() else {
            return reject("Chưa có ca thi nào đang mở phòng chờ.".to_string());
        };
        if session.id != session_id
            || !session.lobby_open
            || session.state != SessionState::Waiting
            || !session.matches_room(room_name)
        {
            return reject(
                "Phòng chờ của ca này đã đóng hoặc không thuộc phòng máy này. Em chờ thầy cô hướng dẫn nhé."
                    .to_string(),
            );
        }
        let Some(pos) = session
            .roster
            .iter()
            .position(|st| st.student_id == student_id.trim())
        else {
            session.log_identity(
                "claim_rejected",
                format!(
                    "Máy {} ({}) chọn mã {} không có trong danh sách lớp {}, đã từ chối.",
                    machine_number(machine_id),
                    machine_id,
                    student_id.trim(),
                    session.class_name
                ),
            );
            let clone = session.clone();
            let _ = persist_session(&inner.data_dir, Some(&clone));
            return reject("Mã học sinh này không có trong danh sách lớp của ca thi.".to_string());
        };
        let student = session.roster[pos].clone();
        if student.is_absent_or_exempt() {
            let label = if student.attendance_status == "absent" {
                "Vắng"
            } else {
                "Miễn thi"
            };
            session.log_identity(
                "claim_rejected",
                format!(
                    "Máy {} ({}) chọn {} ({}) đang {label}, đã từ chối: vắng/miễn thi không chọn tên được.",
                    machine_number(machine_id),
                    machine_id,
                    student.name,
                    student.student_id
                ),
            );
            let clone = session.clone();
            let _ = persist_session(&inner.data_dir, Some(&clone));
            return LobbyClaimOutcome {
                accepted: false,
                message: format!(
                    "Tên {} đang được đánh dấu {label} nên không chọn được. Nếu em có mặt, em báo thầy cô sửa danh sách nhé.",
                    student.name
                ),
                student_id: student.student_id.clone(),
                student_name: student.name.clone(),
            };
        }
        if !student.machine_id.trim().is_empty() && student.machine_id != machine_id {
            let holder = student.machine_id.clone();
            session.log_identity(
                "claim_rejected",
                format!(
                    "Máy {} ({}) chọn trùng {} ({}) đã gắn máy {} ({}), đã từ chối khóa trùng tên.",
                    machine_number(machine_id),
                    machine_id,
                    student.name,
                    student.student_id,
                    machine_number(&holder),
                    holder
                ),
            );
            let clone = session.clone();
            let _ = persist_session(&inner.data_dir, Some(&clone));
            return LobbyClaimOutcome {
                accepted: false,
                message: format!(
                    "Tên {} đã được chọn ở máy số {}. Nếu đó là em bị chọn nhầm máy, em báo thầy cô mở khóa/chuyển máy nhé.",
                    student.name,
                    machine_number(&holder)
                ),
                student_id: student.student_id.clone(),
                student_name: student.name.clone(),
            };
        }
        if let Some(other) = session
            .roster
            .iter()
            .find(|st| st.machine_id == machine_id && st.student_id != student.student_id)
            .cloned()
        {
            session.log_identity(
                "claim_rejected",
                format!(
                    "Máy {} ({}) đã gắn {} ({}) nhưng lại chọn {} ({}), đã từ chối: một máy chỉ một tên.",
                    machine_number(machine_id),
                    machine_id,
                    other.name,
                    other.student_id,
                    student.name,
                    student.student_id
                ),
            );
            let clone = session.clone();
            let _ = persist_session(&inner.data_dir, Some(&clone));
            return LobbyClaimOutcome {
                accepted: false,
                message: format!(
                    "Máy số {} đã gắn với tên {}. Em báo thầy cô mở khóa nếu chọn nhầm nhé.",
                    machine_number(machine_id),
                    other.name
                ),
                student_id: student.student_id.clone(),
                student_name: student.name.clone(),
            };
        }
        let already = student.identity_confirmed && student.machine_id == machine_id;
        let source_before = student.identity_source.clone();
        {
            let entry = &mut session.roster[pos];
            entry.machine_id = machine_id.to_string();
            if entry.identity_source.is_empty() {
                entry.identity_source = "self".to_string();
            }
            entry.identity_confirmed = true;
            entry.identity_unix = Some(now_unix());
            entry.last_seen_unix = Some(now_unix());
        }
        if !already {
            let how = match source_before.as_str() {
                "preassigned" => "xác nhận tên giáo viên đã gán trước",
                "teacher" => "xác nhận tên giáo viên đã gán/chuyển máy",
                _ => "tự chọn tên",
            };
            session.log_identity(
                "claim",
                format!(
                    "{} ({}) {how} ở máy số {} ({}), đã khóa tên cho máy này.",
                    student.name,
                    student.student_id,
                    machine_number(machine_id),
                    machine_id
                ),
            );
        }
        let class_name = session.class_name.clone();
        let clone = session.clone();
        let _ = persist_session(&inner.data_dir, Some(&clone));
        LobbyClaimOutcome {
            accepted: true,
            message: format!(
                "Đã xác nhận {} · lớp {} · máy số {}. Em chờ thầy cô bắt đầu ca thi nhé.",
                student.name,
                class_name,
                machine_number(machine_id)
            ),
            student_id: student.student_id.clone(),
            student_name: student.name.clone(),
        }
    }

    /// Giáo viên gán máy trước (ca chờ chưa mở phòng chờ) hoặc
    /// gán/chuyển máy trong phòng chờ. Học sinh vẫn phải xác nhận
    /// trên máy đích, trừ khi `confirm_now` (xác nhận thay cho máy
    /// cũ/hỏng, ghi nhật ký rõ). Trả máy cũ nếu vừa chuyển.
    pub fn teacher_assign_identity(
        &self,
        student_id: &str,
        machine_id: &str,
        confirm_now: bool,
    ) -> Result<Option<String>, String> {
        let machine_id = machine_id.trim();
        if machine_id.is_empty() {
            return Err("Thầy chọn máy đích trước nhé.".to_string());
        }
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let session = inner
            .session
            .as_mut()
            .ok_or_else(|| "Chưa có ca thi nào.".to_string())?;
        if session.state != SessionState::Waiting {
            return Err(
                "Chỉ gán/chuyển máy trong phòng chờ khi ca đang chờ mở; ca đang làm bài thầy dùng Chuyển máy ở bảng ca thi."
                    .to_string(),
            );
        }
        let pos = session
            .roster
            .iter()
            .position(|st| st.student_id == student_id.trim())
            .ok_or_else(|| "Không tìm thấy học sinh này trong danh sách lớp.".to_string())?;
        if session.roster[pos].is_absent_or_exempt() {
            return Err(format!(
                "{} đang Vắng/Miễn thi nên không gán máy được. Thầy đổi trạng thái thành Có mặt trước nếu học sinh có mặt.",
                session.roster[pos].name
            ));
        }
        if let Some(other) = session
            .roster
            .iter()
            .find(|st| st.machine_id == machine_id && st.student_id != student_id.trim())
        {
            return Err(format!(
                "Máy {machine_id} đã gắn với {} ({}). Thầy mở khóa/chuyển máy cho học sinh đó trước, hoặc chọn máy trống khác.",
                other.name, other.student_id
            ));
        }
        let old_machine = session.roster[pos].machine_id.clone();
        let was_confirmed = session.roster[pos].identity_confirmed;
        let name = session.roster[pos].name.clone();
        let lobby_open = session.lobby_open;
        {
            let entry = &mut session.roster[pos];
            entry.machine_id = machine_id.to_string();
            entry.identity_source = if confirm_now {
                "teacher_confirmed".to_string()
            } else if lobby_open {
                "teacher".to_string()
            } else {
                "preassigned".to_string()
            };
            entry.identity_confirmed = confirm_now;
            entry.identity_unix = if confirm_now { Some(now_unix()) } else { None };
        }
        let detail = if !old_machine.trim().is_empty() && old_machine != machine_id {
            format!(
                "Giáo viên chuyển {} ({}) từ máy {old_machine} sang máy {machine_id}{}.",
                name,
                student_id.trim(),
                if confirm_now {
                    " và xác nhận danh tính thay học sinh"
                } else if was_confirmed {
                    "; học sinh xác nhận lại trên máy mới"
                } else {
                    "; chờ học sinh xác nhận trên máy mới"
                }
            )
        } else if confirm_now {
            format!(
                "Giáo viên gán {} ({}) vào máy {machine_id} và xác nhận danh tính thay học sinh (máy cũ/hỏng không tự xác nhận được).",
                name,
                student_id.trim()
            )
        } else if lobby_open {
            format!(
                "Giáo viên gán {} ({}) vào máy {machine_id}; chờ học sinh xác nhận trên máy.",
                name,
                student_id.trim()
            )
        } else {
            format!(
                "Giáo viên gán trước {} ({}) vào máy {machine_id}; học sinh xác nhận trên máy khi phòng chờ mở.",
                name,
                student_id.trim()
            )
        };
        session.log_identity(
            if confirm_now {
                "teacher_confirm"
            } else if !old_machine.trim().is_empty() && old_machine != machine_id {
                "teacher_transfer"
            } else if lobby_open {
                "teacher_assign"
            } else {
                "preassign"
            },
            detail,
        );
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok(
            if old_machine.trim().is_empty() || old_machine == machine_id {
                None
            } else {
                Some(old_machine)
            },
        )
    }

    /// Mở khóa chọn nhầm: gỡ gắn máy + xác nhận của một học sinh để
    /// em chọn lại trên máy tốt khác (tên hết bị khóa trùng). Trả máy
    /// vừa gỡ để gửi lại màn chọn tên cho máy đó.
    pub fn unlock_identity(&self, student_id: &str) -> Result<Option<String>, String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let session = inner
            .session
            .as_mut()
            .ok_or_else(|| "Chưa có ca thi nào.".to_string())?;
        if session.state != SessionState::Waiting {
            return Err(
                "Ca đã bắt đầu nên không mở khóa danh tính được; thầy dùng Chuyển máy nếu máy hỏng giữa giờ."
                    .to_string(),
            );
        }
        let pos = session
            .roster
            .iter()
            .position(|st| st.student_id == student_id.trim())
            .ok_or_else(|| "Không tìm thấy học sinh này trong danh sách lớp.".to_string())?;
        let old_machine = session.roster[pos].machine_id.clone();
        if old_machine.trim().is_empty() && !session.roster[pos].identity_confirmed {
            return Err(format!(
                "{} chưa gắn máy nào nên không cần mở khóa.",
                session.roster[pos].name
            ));
        }
        let name = session.roster[pos].name.clone();
        {
            let entry = &mut session.roster[pos];
            entry.machine_id = String::new();
            entry.identity_source = String::new();
            entry.identity_confirmed = false;
            entry.identity_unix = None;
        }
        session.log_identity(
            "unlock",
            format!(
                "Giáo viên mở khóa chọn nhầm cho {} ({}) khỏi máy {old_machine}; học sinh chọn lại tên trên máy khác được.",
                name,
                student_id.trim()
            ),
        );
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok(if old_machine.trim().is_empty() {
            None
        } else {
            Some(old_machine)
        })
    }

    /// Đổi Có mặt/Vắng/Miễn thi trong lúc ca chờ (kể cả đang mở phòng
    /// chờ): vắng/miễn thi gỡ gắn máy ngay và không chọn tên được nữa;
    /// đổi lại Có mặt thì học sinh chọn tên như thường.
    pub fn set_lobby_attendance(
        &self,
        student_id: &str,
        status: &str,
    ) -> Result<Option<String>, String> {
        if !matches!(status, "present" | "absent" | "exempt") {
            return Err("Trạng thái phải là Có mặt, Vắng hoặc Miễn thi.".to_string());
        }
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let session = inner
            .session
            .as_mut()
            .ok_or_else(|| "Chưa có ca thi nào.".to_string())?;
        if session.state != SessionState::Waiting {
            return Err(
                "Ca đã bắt đầu nên không đổi Vắng/Miễn thi trong phòng chờ được nữa.".to_string(),
            );
        }
        let pos = session
            .roster
            .iter()
            .position(|st| st.student_id == student_id.trim())
            .ok_or_else(|| "Không tìm thấy học sinh này trong danh sách lớp.".to_string())?;
        let old_machine = session.roster[pos].machine_id.clone();
        let name = session.roster[pos].name.clone();
        {
            let entry = &mut session.roster[pos];
            entry.attendance_status = status.to_string();
            if status != "present" {
                entry.machine_id = String::new();
                entry.identity_source = String::new();
                entry.identity_confirmed = false;
                entry.identity_unix = None;
            }
        }
        let label = match status {
            "absent" => "Vắng",
            "exempt" => "Miễn thi",
            _ => "Có mặt",
        };
        session.log_identity(
            "attendance",
            format!(
                "Giáo viên đánh dấu {} ({}) là {label}{}.",
                name,
                student_id.trim(),
                if status != "present" && !old_machine.trim().is_empty() {
                    format!("; đã gỡ gắn máy {old_machine}, tên không chọn được nữa")
                } else {
                    String::new()
                }
            ),
        );
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok(if old_machine.trim().is_empty() {
            None
        } else {
            Some(old_machine)
        })
    }

    /// Máy đã xác nhận danh tính trong phòng chờ (để API kiểm tra
    /// trực tuyến/đủ khả năng trước khi bắt đầu đồng loạt).
    pub fn lobby_confirmed_machines(&self) -> Vec<String> {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .filter(|s| s.lobby_open && s.state == SessionState::Waiting)
            .map(|s| {
                s.roster
                    .iter()
                    .filter(|st| !st.is_absent_or_exempt() && st.identity_confirmed)
                    .map(|st| st.machine_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Bắt đầu ca đồng loạt từ phòng chờ: chỉ khi mọi học sinh có mặt
    /// đã xác nhận danh tính trên đúng một máy, vắng/miễn thi không
    /// giữ máy. Trả (mã ca, danh sách máy nhận đề). Đồng hồ tính từ
    /// lệnh này cho cả lớp; máy kết nối lại sau đó nhận đề như cũ.
    pub fn start_lobby(&self, room_name: &str) -> Result<(String, Vec<String>), String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let session = inner
            .session
            .as_mut()
            .ok_or_else(|| "Chưa có ca thi nào.".to_string())?;
        if !session.matches_room(room_name) {
            return Err(format!(
                "Ca lớp {} thuộc phòng {}, không bắt đầu ở phòng {} được.",
                session.class_name, session.room_name, room_name
            ));
        }
        if session.state != SessionState::Waiting || !session.lobby_open {
            return Err("Phòng chờ chưa mở nên chưa bắt đầu ca từ phòng chờ được.".to_string());
        }
        validate_waiting_start(session, true)?;
        let now = now_unix();
        session.started_unix = now;
        session.ends_unix = now + session.duration_mins as i64 * 60;
        session.state = SessionState::Running;
        session.lobby_open = false;
        let machines: Vec<String> = session
            .roster
            .iter()
            .filter(|st| !st.is_absent_or_exempt())
            .map(|st| st.machine_id.clone())
            .collect();
        session.log_identity(
            "lobby_start",
            format!(
                "Giáo viên bắt đầu ca đồng loạt từ phòng chờ: {} học sinh có mặt đã xác nhận danh tính nhận đề cùng lúc, đồng hồ {} phút tính từ lệnh này.",
                machines.len(),
                session.duration_mins
            ),
        );
        let id = session.id.clone();
        let clone = session.clone();
        persist_session(&inner.data_dir, Some(&clone))?;
        Ok((id, machines))
    }

    /// Trạng thái ca thi cho giao diện giáo viên, kèm kiểm tra sẵn sàng
    /// chi tiết từng máy (đợt 2). Chưa có ca: `{"ok":true,"session":null}`.
    pub fn session_json(&self, stations: &[StationInfo]) -> String {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"session\":null}".to_string();
        };
        let now = now_unix();
        let mut ready = 0usize;
        let mut submitted = 0usize;
        let mut pending_total = 0usize;
        let mut practical_pending_total = 0usize;
        let mut practical_collected = 0usize;
        let mut violations_new = 0usize;
        let students: Vec<String> = session
            .roster
            .iter()
            .map(|student| {
                let station = stations
                    .iter()
                    .find(|st| st.machine_id == student.machine_id);
                let online = station.map(|st| st.online).unwrap_or(false);
                let exam_cap = station.map(|st| st.exam_cap).unwrap_or(false);
                let version = station.map(|st| st.version.as_str()).unwrap_or("");
                let probe = inner
                    .probes
                    .get(&student.machine_id)
                    .filter(|pr| now - pr.received_unix <= 300);
                let checks = readiness_checks(
                    Some(&session.exam),
                    Some(&session.practical),
                    Some(session),
                    Some(student),
                    station,
                    probe,
                    now,
                );
                let is_ready = checks_ready(&checks);
                if is_ready && !student.is_absent_or_exempt() {
                    ready += 1;
                }
                if student.submitted {
                    submitted += 1;
                }
                let g = grade_student(session, student);
                pending_total += g.pending_qids.len();
                practical_pending_total += g.practical_pending;
                if matches!(
                    student.practical_status.as_str(),
                    "submitted" | "collected" | "deleted"
                ) {
                    practical_collected += 1;
                }
                let v_new = student
                    .violations
                    .iter()
                    .filter(|v| v.status == "new")
                    .count();
                violations_new += v_new;
                let readiness = if student.is_absent_or_exempt() {
                    student.attendance_status.as_str()
                } else if student.submitted {
                    "submitted"
                } else if !online {
                    "offline"
                } else if !exam_cap {
                    "unsupported"
                } else if is_ready {
                    "ready"
                } else {
                    "not_ready"
                };
                format!(
                    "{{\"student_id\":{},\"name\":{},\"machine_id\":{},\"attendance_status\":{},\
                     \"identity_status\":{},\"identity_source\":{},\"identity_confirmed\":{},\
                     \"identity_unix\":{},\"machine_number\":{},\"exam_v4_cap\":{},\
                     \"online\":{},\"exam_cap\":{},\"version\":{},\"ready\":{},\
                     \"readiness\":{},\"checks\":[{}],\"seq\":{},\"answered\":{},\
                     \"total_questions\":{},\"submitted\":{},\"submitted_unix\":{},\
                     \"focus\":{},\"violations_total\":{},\"violations_new\":{},\
                     \"last_seen_unix\":{},\"collect_requested\":{},\
                     \"auto_milli\":{},\"essay_milli\":{},\"total_milli\":{},\
                     \"max_milli\":{},\"pending_essay\":{},\"score10\":{:.2},\
                     \"theory_scaled_milli\":{},\"practical_status\":{},\
                     \"practical_files\":{},\"practical_complete\":{},\
                     \"practical_missing\":[{}],\"practical_auto_milli\":{},\
                     \"practical_manual_milli\":{},\"practical_final_milli\":{},\
                     \"practical_pending\":{},\"practical_last_unix\":{},\
                     \"practical_message\":{},\"practical_warning\":{},\
                     \"practical_inconclusive_checks\":{}}}",
                    jstr(&student.student_id),
                    jstr(&student.name),
                    jstr(&student.machine_id),
                    jstr(&student.attendance_status),
                    jstr(identity_status(student)),
                    jstr(&student.identity_source),
                    student.identity_confirmed,
                    jopt_i64(student.identity_unix),
                    jstr(station.map(|st| st.machine_number.as_str()).unwrap_or("")),
                    station.map(|st| st.exam_v4_cap).unwrap_or(false),
                    online,
                    exam_cap,
                    jstr(version),
                    is_ready,
                    jstr(readiness),
                    checks_json(&checks),
                    student.seq,
                    student.answered_count(),
                    session.exam.questions.len(),
                    student.submitted,
                    jopt_i64(student.submitted_unix),
                    student.focus,
                    student.violations.len(),
                    v_new,
                    jopt_i64(student.last_seen_unix),
                    student.collect_requested,
                    g.auto_milli,
                    g.essay_milli,
                    g.total_milli,
                    g.max_milli,
                    g.pending_qids.len(),
                    score10(g.total_milli, g.max_milli),
                    g.theory_scaled_milli,
                    jstr(&student.practical_status),
                    student.practical_files.len(),
                    student
                        .practical_evaluation
                        .as_ref()
                        .map(|e| e.complete)
                        .unwrap_or(false),
                    student
                        .practical_evaluation
                        .as_ref()
                        .map(|e| {
                            e.missing_files
                                .iter()
                                .map(|f| jstr(f))
                                .collect::<Vec<_>>()
                                .join(",")
                        })
                        .unwrap_or_default(),
                    g.practical_auto_milli,
                    jopt_i64(g.practical_manual_milli),
                    g.practical_final_milli,
                    g.practical_pending,
                    jopt_i64(student.practical_last_unix),
                    jstr(&student.practical_message),
                    jstr(&student.practical_warning),
                    student
                        .practical_evaluation
                        .as_ref()
                        .map(|e| e.inconclusive_checks)
                        .unwrap_or(0)
                )
            })
            .collect();
        let identity_log_json: Vec<String> = session
            .identity_log
            .iter()
            .map(|(unix, kind, detail)| {
                format!(
                    "{{\"unix\":{},\"time_text\":{},\"kind\":{},\"detail\":{}}}",
                    unix,
                    jstr(&fmt_unix_vn(*unix)),
                    jstr(kind),
                    jstr(detail)
                )
            })
            .collect();
        let lobby_present = session
            .roster
            .iter()
            .filter(|st| !st.is_absent_or_exempt())
            .count();
        let lobby_confirmed = session
            .roster
            .iter()
            .filter(|st| !st.is_absent_or_exempt() && st.identity_confirmed)
            .count();
        let lobby_unclaimed = session
            .roster
            .iter()
            .filter(|st| !st.is_absent_or_exempt() && st.machine_id.trim().is_empty())
            .count();
        let max_milli: i64 = if session.practical.enabled {
            session.practical.theory_points_milli + session.practical.practical_points_milli
        } else {
            session.exam.questions.iter().map(|q| q.points_milli).sum()
        };
        format!(
            "{{\"ok\":true,\"session\":{{\"id\":{},\"exam_id\":{},\"title\":{},\
             \"subject\":{},\"grade\":{},\"class_name\":{},\"room_name\":{},\"state\":{},\
             \"started_unix\":{},\"ends_unix\":{},\"remaining_secs\":{},\
             \"duration_mins\":{},\"show_score\":{},\"lock_internet\":{},\
             \"question_count\":{},\"image_count\":{},\"max_milli\":{},\
             \"key_changes\":{},\"practical_enabled\":{},\"practical_folder\":{},\
             \"theory_points_milli\":{},\"practical_points_milli\":{},\
             \"lobby_open\":{},\"lobby_opened_unix\":{},\
             \"summary\":{{\"total\":{},\"ready\":{},\"submitted\":{},\
             \"pending_essay\":{},\"violations_new\":{},\
             \"practical_collected\":{},\"practical_pending\":{},\
             \"lobby_present\":{},\"lobby_confirmed\":{},\"lobby_unclaimed\":{}}},\
             \"identity_log\":[{}],\"students\":[{}]}}}}",
            jstr(&session.id),
            jstr(&session.exam.id),
            jstr(&session.exam.title),
            jstr(&session.exam.subject),
            jstr(&session.exam.grade),
            jstr(&session.class_name),
            jstr(&session.room_name),
            jstr(session.state.as_str()),
            session.started_unix,
            session.ends_unix,
            session.remaining_secs(now),
            session.duration_mins,
            session.show_score,
            session.lock_internet,
            session.exam.questions.len(),
            session.exam.images.len(),
            max_milli,
            session.key_history.len(),
            session.practical.enabled,
            jstr(&session.practical_folder),
            session.practical.theory_points_milli,
            session.practical.practical_points_milli,
            session.lobby_open,
            session.lobby_opened_unix,
            session.roster.len(),
            ready,
            submitted,
            pending_total,
            violations_new,
            practical_collected,
            practical_pending_total,
            lobby_present,
            lobby_confirmed,
            lobby_unclaimed,
            identity_log_json.join(","),
            students.join(",")
        )
    }

    /// Ghi báo cáo dò sẵn sàng một máy gửi về (gói ExamReadiness).
    pub fn record_probe(&self, machine_id: &str, mut report: ProbeReport) {
        report.received_unix = now_unix();
        let mut inner = self.lock();
        inner.probes.insert(machine_id.to_string(), report);
    }

    /// Xóa báo cáo dò sẵn sàng (chuyển phòng): báo cáo của máy phòng
    /// cũ không thành báo cáo của máy trùng mã ở phòng mới.
    pub fn clear_probes(&self) {
        self.lock().probes.clear();
    }

    /// Chuẩn bị một lượt dò sẵn sàng: trả (mã lượt dò, các máy cần dò,
    /// số ảnh kỳ vọng, byte ảnh kỳ vọng) theo đề đã chọn hoặc ca đang chạy.
    pub fn begin_probe(
        &self,
        exam_id: &str,
        machines: &[String],
    ) -> (String, Vec<String>, u32, u32) {
        let inner = self.lock();
        let exam = inner
            .exams
            .iter()
            .find(|e| e.id == exam_id)
            .or_else(|| inner.session.as_ref().map(|s| &s.exam));
        let (images, bytes) = match exam {
            Some(exam) => (
                exam.images.len() as u32,
                exam.images.iter().map(|i| i.data_b64.len() as u32).sum(),
            ),
            None => (0, 0),
        };
        let targets = if machines.is_empty() {
            inner
                .session
                .as_ref()
                .map(|s| s.roster.iter().map(|r| r.machine_id.clone()).collect())
                .unwrap_or_default()
        } else {
            machines.to_vec()
        };
        (new_id("probe"), targets, images, bytes)
    }

    /// Số máy đã trả lời lượt dò `probe_id` (để API chờ đủ rồi mới trả).
    pub fn probe_received_count(&self, probe_id: &str, machines: &[String]) -> usize {
        let inner = self.lock();
        machines
            .iter()
            .filter(|m| {
                inner
                    .probes
                    .get(*m)
                    .map(|pr| pr.probe_id == probe_id)
                    .unwrap_or(false)
            })
            .count()
    }

    /// Kiểm tra sẵn sàng chi tiết trước khi phát đề (đợt 2):
    /// `{ok, ready, students:[{student_id,name,machine_id,ready,checks}]}`.
    pub fn readiness_json(
        &self,
        exam_id: &str,
        roster: &[(String, String, String)],
        stations: &[StationInfo],
    ) -> String {
        self.readiness_json_with_practical(exam_id, roster, stations, None)
    }

    pub fn readiness_json_with_practical(
        &self,
        exam_id: &str,
        roster: &[(String, String, String)],
        stations: &[StationInfo],
        practical: Option<PracticalConfig>,
    ) -> String {
        let inner = self.lock();
        let now = now_unix();
        let exam = inner.exams.iter().find(|e| e.id == exam_id);
        let mut all_ready = exam.is_some() && !roster.is_empty();
        let rows: Vec<String> = roster
            .iter()
            .map(|(student_id, name, machine_id)| {
                let station = stations.iter().find(|st| &st.machine_id == machine_id);
                let probe = inner
                    .probes
                    .get(machine_id)
                    .filter(|pr| now - pr.received_unix <= 300);
                let checks =
                    readiness_checks(exam, practical.as_ref(), None, None, station, probe, now);
                let ready = checks_ready(&checks);
                if !ready {
                    all_ready = false;
                }
                format!(
                    "{{\"student_id\":{},\"name\":{},\"machine_id\":{},\"ready\":{},\"checks\":[{}]}}",
                    jstr(student_id),
                    jstr(name),
                    jstr(machine_id),
                    ready,
                    checks_json(&checks)
                )
            })
            .collect();
        format!(
            "{{\"ok\":true,\"ready\":{},\"exam_found\":{},\"students\":[{}]}}",
            all_ready,
            exam.is_some(),
            rows.join(",")
        )
    }

    /// Ca hiện tại có dùng tính năng đợt 2 không (để không gửi đề cho
    /// máy bản cũ chưa hỗ trợ, tránh hiển thị sai loại câu).
    pub fn session_needs_v2(&self) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| exam_needs_v2(&s.exam))
            .unwrap_or(false)
    }

    pub fn session_needs_v3(&self) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| s.practical.enabled)
            .unwrap_or(false)
    }

    /// Tên phòng ca hiện tại thuộc về (`None` khi chưa có ca; chuỗi
    /// rỗng là ca cũ chưa được gán phòng hiện tại).
    pub fn session_room_name(&self) -> Option<String> {
        let inner = self.lock();
        inner.session.as_ref().map(|s| s.room_name.clone())
    }

    /// Ca hiện tại có thuộc phòng `room_name` không (ca cũ rỗng phòng
    /// coi như phòng hiện tại; chưa có ca thì `false`).
    pub fn session_matches_room(&self, room_name: &str) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| s.matches_room(room_name))
            .unwrap_or(false)
    }

    /// Còn ca chưa kết thúc không (đang chạy/tạm dừng/hết giờ/đang
    /// thu). Dùng để chặn chuyển phòng giữa ca.
    pub fn has_unfinished_session(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        inner
            .session
            .as_ref()
            .map(|s| {
                s.lobby_open
                    || matches!(
                        s.state,
                        SessionState::Running
                            | SessionState::Paused
                            | SessionState::Closing
                            | SessionState::Expired
                    )
            })
            .unwrap_or(false)
    }

    /// Máy đang làm phần lý thuyết của ca chưa kết thúc thuộc phòng
    /// `room_name` (chưa nộp bài). Chiếu màn hình/khóa màn hình lên
    /// các máy này giữa giờ sẽ chiếm tiêu điểm cửa sổ làm bài và ghi
    /// vi phạm chuyển cửa sổ oan, nên máy giáo viên chặn hai lệnh đó
    /// tới đúng các máy này; máy ngoài ca hoặc đã nộp không bị chặn.
    pub fn theory_exam_active_machines(&self, room_name: &str) -> Vec<String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        // Phòng chờ đang mở cũng là màn hình kiosk danh tính: chiếu/
        // khóa/điểm danh lên máy đã gắn tên sẽ chiếm màn xác nhận.
        let lobby_active = session.state == SessionState::Waiting && session.lobby_open;
        if (matches!(session.state, SessionState::Finished)
            || (session.state == SessionState::Waiting && !lobby_active))
            || !session.matches_room(room_name)
            || session.exam.questions.is_empty()
        {
            return Vec::new();
        }
        session
            .roster
            .iter()
            .filter(|st| !st.submitted && !st.machine_id.trim().is_empty())
            .map(|st| st.machine_id.clone())
            .collect()
    }

    /// Mọi ca đang cần bảo vệ khỏi lệnh nguy hiểm ngoài luồng kiểm
    /// tra, ca đang chọn trước rồi tới ca đã lưu riêng chưa thu xong.
    /// Xem bảng trạng thái ở [`ExamGuardSession`]. Máy chủ dùng ảnh
    /// chụp này cho mọi đường gửi lệnh (máy giáo viên lẫn điện thoại
    /// LAN đều qua cùng máy chủ) và cho chặn cập nhật máy học sinh.
    pub fn exam_guard_sessions(&self) -> Vec<ExamGuardSession> {
        fn guard_session(session: &Session, active: bool, now: i64) -> Option<ExamGuardSession> {
            // Ca lưu riêng không qua `expire_locked` (chỉ ca đang chọn
            // mới tự chuyển hết giờ + phát lệnh thu): quá giờ thì báo
            // đúng trạng thái hết giờ để thông báo/nút mở ca không nói
            // "đang làm bài" cho ca đã hết giờ từ lâu.
            let state = if session.state == SessionState::Running
                && session.ends_unix > 0
                && now >= session.ends_unix
            {
                SessionState::Expired
            } else {
                session.state
            };
            let lobby_open = state == SessionState::Waiting && session.lobby_open;
            let blocking = lobby_open
                || matches!(
                    state,
                    SessionState::Running
                        | SessionState::Paused
                        | SessionState::Expired
                        | SessionState::Closing
                );
            if !blocking {
                return None;
            }
            let mut protected_machine_ids: Vec<String> = Vec::new();
            let mut uncollected_count = 0usize;
            for student in &session.roster {
                if student.is_absent_or_exempt() || student_fully_collected(session, student) {
                    continue;
                }
                uncollected_count += 1;
                let machine_id = student.machine_id.trim();
                if !machine_id.is_empty()
                    && !protected_machine_ids.iter().any(|id| id == machine_id)
                {
                    protected_machine_ids.push(machine_id.to_string());
                }
            }
            // Chuyển máy hai pha đang chờ: cả máy cũ (bài chưa thu đủ)
            // lẫn máy đích (sắp nhận bài khôi phục) đều không được
            // nhận lệnh nguy hiểm giữa chừng.
            if let Some((from, to, _, _, _)) = &session.pending_transfer {
                for machine_id in [from, to] {
                    let machine_id = machine_id.trim();
                    if !machine_id.is_empty()
                        && !protected_machine_ids.iter().any(|id| id == machine_id)
                    {
                        protected_machine_ids.push(machine_id.to_string());
                    }
                }
            }
            let applied_locks = if lobby_open {
                (false, false, false)
            } else {
                let practical = &session.practical;
                (
                    (session.lock_internet
                        && matches!(
                            state,
                            SessionState::Running
                                | SessionState::Paused
                                | SessionState::Expired
                                | SessionState::Closing
                        ))
                        || (practical.enabled && practical.lock_internet),
                    practical.enabled && practical.lock_usb,
                    if practical.enabled {
                        practical.block_other_apps
                    } else {
                        true
                    },
                )
            };
            Some(ExamGuardSession {
                session_id: session.id.clone(),
                class_name: session.class_name.clone(),
                room_name: session.room_name.clone(),
                state: state.as_str().to_string(),
                lobby_open,
                active,
                uncollected_count,
                protected_machine_ids,
                applied_locks,
            })
        }

        let mut inner = self.lock();
        expire_locked(&mut inner);
        let now = now_unix();
        let mut out: Vec<ExamGuardSession> = Vec::new();
        if let Some(session) = &inner.session {
            if let Some(guard) = guard_session(session, true, now) {
                out.push(guard);
            }
        }
        for session in &inner.archived_sessions {
            if out.iter().any(|guard| guard.session_id == session.id) {
                continue;
            }
            if let Some(guard) = guard_session(session, false, now) {
                out.push(guard);
            }
        }
        out
    }

    /// Gán phòng hiện tại cho ca cũ khôi phục từ file chưa có trường
    /// phòng (rỗng = phòng hiện tại lúc khôi phục), rồi lưu lại để
    /// lần khởi động sau ca đã gắn đúng phòng đó. Ca đã có phòng thì
    /// không đổi. Trả `true` khi vừa gán.
    pub fn bind_legacy_session_room(&self, room_name: &str) -> bool {
        let room_name = room_name.trim();
        if room_name.is_empty() {
            return false;
        }
        let mut inner = self.lock();
        let Some(session) = &mut inner.session else {
            return false;
        };
        if !session.room_name.is_empty() {
            return false;
        }
        session.room_name = room_name.to_string();
        let session = inner.session.clone();
        if let Err(e) = persist_session(&inner.data_dir, session.as_ref()) {
            eprintln!("[exam] Không lưu được phòng cho ca cũ đã khôi phục: {e}");
        }
        true
    }

    pub fn practical_needs_collect(&self, machine_id: &str) -> bool {
        self.practical_needs_collect_in_room(None, machine_id)
    }

    pub fn practical_needs_collect_in_room(
        &self,
        room_name: Option<&str>,
        machine_id: &str,
    ) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| {
                room_name.map(|room| s.matches_room(room)).unwrap_or(true)
                    && s.practical.enabled
                    && s.roster.iter().any(|r| {
                        r.machine_id == machine_id
                            && (r.practical_collect_requested
                                || matches!(
                                    s.state,
                                    SessionState::Expired
                                        | SessionState::Closing
                                        | SessionState::Finished
                                ) && !matches!(
                                    r.practical_status.as_str(),
                                    "submitted" | "collected" | "deleted"
                                ))
                    })
            })
            .unwrap_or(false)
    }

    pub fn practical_config(&self) -> Option<PracticalConfig> {
        let inner = self.lock();
        inner.session.as_ref().map(|s| s.practical.clone())
    }

    /// Gói phát đề cho từng máy trong danh sách lớp:
    /// `(machine_id, session_id, student_name, class_name, remaining_secs,
    /// show_score, payload)`. Payload là `student_payload_json` với seed
    /// riêng và bài làm đã nhận trước đó (máy kết nối lại làm tiếp đúng
    /// chỗ cũ). Ca đã kết thúc thì rỗng; hết giờ vẫn trả với
    /// `remaining_secs = 0` để máy niêm phong bài.
    pub fn start_payloads(&self) -> Vec<(String, String, String, String, i64, bool, String)> {
        self.start_payloads_for_room(None)
    }

    /// Như `start_payloads` nhưng chỉ khi ca thuộc đúng phòng
    /// `room_name`: máy phòng khác trùng mã không nhận đề của ca này.
    /// Đường sản xuất luôn truyền phòng đang phục vụ.
    pub fn start_payloads_for_room(
        &self,
        room_name: Option<&str>,
    ) -> Vec<(String, String, String, String, i64, bool, String)> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        if room_name
            .map(|room| !session.matches_room(room))
            .unwrap_or(false)
        {
            return Vec::new();
        }
        if matches!(
            session.state,
            SessionState::Waiting | SessionState::Closing | SessionState::Finished
        ) {
            return Vec::new();
        }
        let remaining = session.remaining_secs(now_unix());
        session
            .roster
            .iter()
            .filter(|student| !student.is_absent_or_exempt() && !student.machine_id.is_empty())
            .map(|student| {
                let mut payload =
                    student_payload_json(&session.exam, student.seed, &student.answers);
                if session.practical.enabled && payload.ends_with('}') {
                    payload.pop();
                    payload.push_str(",\"practical\":");
                    payload.push_str(&practical_student_json(
                        &session.practical,
                        &session.practical_folder,
                    ));
                    payload.push('}');
                }
                (
                    student.machine_id.clone(),
                    session.id.clone(),
                    student.name.clone(),
                    session.class_name.clone(),
                    remaining,
                    session.show_score,
                    payload,
                )
            })
            .collect()
    }

    /// Danh sách máy/session để gửi lệnh điều khiển ở mọi trạng thái ca,
    /// kể cả Closing/Finished (không phụ thuộc payload phát đề).
    pub fn control_targets(&self) -> Vec<(String, String, i64)> {
        self.control_targets_for_room(None)
    }

    /// Như `control_targets` nhưng chỉ khi ca thuộc đúng phòng
    /// `room_name` (lệnh thu/mở khóa/điều khiển không tới máy phòng
    /// khác trùng mã). Đường sản xuất luôn truyền phòng đang phục vụ
    /// hoặc phòng của ca.
    pub fn control_targets_for_room(&self, room_name: Option<&str>) -> Vec<(String, String, i64)> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        match &inner.session {
            Some(session)
                if room_name
                    .map(|room| session.matches_room(room))
                    .unwrap_or(true) =>
            {
                session
                    .roster
                    .iter()
                    .filter(|student| {
                        !student.is_absent_or_exempt() && !student.machine_id.is_empty()
                    })
                    .map(|student| {
                        (
                            student.machine_id.clone(),
                            session.id.clone(),
                            session.remaining_secs(now_unix()),
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn selected_present_machines(&self) -> Vec<String> {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .map(|s| {
                s.roster
                    .iter()
                    .filter(|r| !r.is_absent_or_exempt() && !r.machine_id.is_empty())
                    .map(|r| r.machine_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn session_state(&self) -> Option<String> {
        let inner = self.lock();
        inner.session.as_ref().map(|s| s.state.as_str().to_string())
    }

    pub fn machine_fully_collected(&self, machine_id: &str) -> bool {
        self.machine_fully_collected_in_room(None, machine_id)
    }

    pub fn machine_fully_collected_in_room(
        &self,
        room_name: Option<&str>,
        machine_id: &str,
    ) -> bool {
        let inner = self.lock();
        inner
            .session
            .as_ref()
            .filter(|session| {
                room_name
                    .map(|room| session.matches_room(room))
                    .unwrap_or(true)
            })
            .and_then(|session| {
                session
                    .student(machine_id)
                    .map(|student| student_fully_collected(session, student))
            })
            .unwrap_or(false)
    }

    /// Payload phát lại cho đúng một máy khi kết nối lại/mở lại bài;
    /// máy đã nộp thì không phát lại.
    pub fn start_payload_for(
        &self,
        machine_id: &str,
    ) -> Option<(String, String, String, String, i64, bool, String)> {
        self.start_payload_for_in_room(None, machine_id)
    }

    /// Như `start_payload_for` nhưng máy kết nối lại ở phòng khác
    /// (trùng mã) không nhận lại đề của ca này.
    pub fn start_payload_for_in_room(
        &self,
        room_name: Option<&str>,
        machine_id: &str,
    ) -> Option<(String, String, String, String, i64, bool, String)> {
        let submitted = {
            let inner = self.lock();
            inner.session.as_ref().and_then(|s| {
                s.roster
                    .iter()
                    .find(|r| r.machine_id == machine_id)
                    .map(|r| r.submitted)
            })
        };
        if submitted != Some(false) {
            return None;
        }
        self.start_payloads_for_room(room_name)
            .into_iter()
            .find(|p| p.0 == machine_id)
    }

    /// Nhận một gói bài làm từ máy học sinh. Chỉ gói có `seq` mới hơn gói
    /// đã nhận mới được áp dụng; đã nộp thì chốt (gói sau bị từ chối, trừ
    /// khi giáo viên mở lại); hết giờ/kết thúc ca vẫn nhận gói niêm phong
    /// `submitted=true` để không mất bài, nhưng không nhận sửa bài nữa.
    /// Mỗi lần nhận đều lưu xuống đĩa trước khi xác nhận, nhưng chỉ
    /// ghi tăng dần phần thay đổi của học sinh này vào nhật ký tự lưu
    /// (kèm fsync), không ghi lại toàn bộ ca thi sau mỗi lần sửa bài.
    ///
    /// Trả `(accepted, message)`: `accepted=false` kèm lý do
    /// (`stale`/`sealed`/`expired`/`finished`) khi gói bị bỏ qua; `Err` khi
    /// sai ca/máy (không thuộc danh sách lớp).
    pub fn record_answer(
        &self,
        machine_id: &str,
        session_id: &str,
        seq: u64,
        answers: Vec<Answer>,
        submitted: bool,
        focus: u32,
    ) -> Result<(bool, String), String> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        if inner
            .session
            .as_ref()
            .map(|x| x.id != session_id)
            .unwrap_or(true)
        {
            // Bài niêm phong gửi muộn của ca đã lưu trữ (dạy nối tiết):
            // ghi đúng ca cũ, không bỏ mất bài.
            if let Some(pos) = inner
                .archived_sessions
                .iter()
                .position(|x| x.id == session_id)
            {
                if !submitted {
                    return Ok((false, "archived".to_string()));
                }
                let mut archived = inner.archived_sessions[pos].clone();
                let Some(student) = archived
                    .roster
                    .iter_mut()
                    .find(|r| r.machine_id == machine_id && !r.is_absent_or_exempt())
                else {
                    return Err(format!(
                        "Máy {machine_id} không nằm trong danh sách lớp của ca đã lưu."
                    ));
                };
                if student.submitted {
                    return Ok((true, "submitted".to_string()));
                }
                if seq <= student.seq {
                    return Ok((false, "stale".to_string()));
                }
                student.answers = translate_student_answers(&archived.exam, student.seed, &answers);
                student.seq = seq;
                student.submitted = true;
                student.submitted_unix = Some(now_unix());
                student.last_seen_unix = Some(now_unix());
                student.collect_requested = false;
                student.focus = student.focus.max(focus);
                persist_archived_session(&inner.data_dir, &archived)?;
                inner.archived_sessions[pos] = archived;
                return Ok((true, "submitted".to_string()));
            }
            return Err("Gói bài làm thuộc ca kiểm tra khác, đã bỏ qua.".to_string());
        }
        let Some(session) = &inner.session else {
            return Err("Hiện không có ca kiểm tra nào đang mở.".to_string());
        };
        let Some(student) = session.student(machine_id) else {
            return Err(format!(
                "Máy {machine_id} không nằm trong danh sách lớp của ca này."
            ));
        };
        // Nộp trùng (gửi lại gói niêm phong khi mất biên nhận) phải được
        // xác nhận submitted=true, nếu không máy học sinh kẹt niêm phong
        // và gửi lại vô hạn. Nội dung gói trùng bị bỏ qua, bài đã chốt
        // giữ nguyên.
        if student.submitted {
            return Ok(if submitted {
                (true, "submitted".to_string())
            } else {
                (false, "sealed".to_string())
            });
        }
        if seq <= student.seq {
            return Ok((false, "stale".to_string()));
        }
        if !matches!(session.state, SessionState::Running | SessionState::Paused) && !submitted {
            return Ok((false, session.state.as_str().to_string()));
        }
        // Dịch token phương án/ý/ghép nối trong payload về mã gốc theo
        // seed riêng của học sinh trước khi lưu/chấm; giá trị không phải
        // token đã phát bị vô hiệu hóa trong hàm dịch.
        let answers = translate_student_answers(&session.exam, student.seed, &answers);
        let now = now_unix();
        // Máy bản cũ chỉ báo số lần chuyển cửa sổ: tổng hợp thành sự
        // kiện vi phạm nếu chưa có sự kiện chi tiết tương ứng (máy đợt 2
        // gửi ExamViolation riêng nên không bị ghi trùng).
        let added_violation = if focus > student.focus {
            let explicit_focus = student
                .violations
                .iter()
                .filter(|v| v.kind_code == 1)
                .count() as u32;
            if focus > explicit_focus {
                Some(Violation {
                    id: new_id("vio"),
                    unix: now,
                    kind_code: 1,
                    severity: violation_severity(1, explicit_focus as usize),
                    detail: format!(
                        "Chuyển khỏi cửa sổ làm bài (lần {focus}, máy bản cũ chỉ báo số lần)"
                    ),
                    active_app: String::new(),
                    window_title: String::new(),
                    status: "new".to_string(),
                    teacher_note: String::new(),
                    handled_unix: None,
                })
            } else {
                None
            }
        } else {
            None
        };
        // Điểm chấm tay gắn với bản bài cũ: học sinh sửa câu tự luận
        // nào thì xóa điểm/nhận xét của đúng câu đó để chấm lại.
        let essay_scores: Vec<(String, i64, String)> = student
            .essay_scores
            .iter()
            .filter(|(qid, _, _)| {
                let is_essay = session
                    .exam
                    .questions
                    .iter()
                    .any(|q| &q.id == qid && q.kind == Kind::Essay);
                if !is_essay {
                    return true;
                }
                let old = student.answers.iter().rev().find(|a| &a.qid == qid);
                let new = answers.iter().rev().find(|a| &a.qid == qid);
                old.map(|a| a.text.trim()) == new.map(|a| a.text.trim())
            })
            .cloned()
            .collect();
        // Trạng thái ca sau gói này (đóng ca xong khi máy cuối nộp đủ),
        // tính trước để bản ghi nhật ký phát lại cho đúng kết quả.
        let state_after = if session.state == SessionState::Closing
            && session.roster.iter().all(|other| {
                if other.machine_id == machine_id {
                    submitted && (!session.practical.enabled || practical_verified(other))
                } else {
                    student_fully_collected(session, other)
                }
            }) {
            SessionState::Finished
        } else {
            session.state
        };
        let record = AnswerJournalRecord {
            journal_seq: session.journal_watermark + 1,
            session_id: session.id.clone(),
            machine_id: machine_id.to_string(),
            student_seq: seq,
            submitted,
            submitted_unix: if submitted {
                Some(now)
            } else {
                student.submitted_unix
            },
            focus: student.focus.max(focus),
            last_seen_unix: Some(now),
            collect_requested: if submitted {
                false
            } else {
                student.collect_requested
            },
            answers,
            essay_scores,
            added_violation,
            state: state_after,
        };
        let data_dir = inner.data_dir.clone();
        let journal_len = std::fs::metadata(session_journal_path(&data_dir))
            .map(|m| m.len())
            .unwrap_or(0);
        if journal_len >= SESSION_JOURNAL_COMPACT_BYTES {
            // Nhật ký đã dài: ghi đầy đủ một lần để nén (bản chụp bao
            // gồm cả gói này, mốc giữ nguyên vì gói này không vào
            // nhật ký). Lưu lỗi thì gói coi như chưa nhận, máy học
            // sinh gửi lại với cùng seq.
            let mut next = session.clone();
            apply_answer_journal_record(&mut next, &record);
            next.journal_watermark = session.journal_watermark;
            persist_session(&data_dir, Some(&next))?;
            inner.session = Some(next);
        } else {
            // Ghi tăng dần + fsync xong mới áp vào bộ nhớ và xác nhận:
            // ghi lỗi thì trạng thái cũ giữ nguyên, máy học sinh gửi
            // lại với cùng seq.
            append_answer_journal(&data_dir, &record)?;
            let session = inner.session.as_mut().expect("đã kiểm tra có ca đang mở");
            apply_answer_journal_record(session, &record);
        }
        Ok((
            true,
            if submitted { "submitted" } else { "accepted" }.to_string(),
        ))
    }

    /// Thông điệp biên nhận gửi học sinh: nộp thành công + ca cho hiện
    /// điểm thì kèm điểm tự động thang 10; còn lại thông điệp thân thiện
    /// thay mã nội bộ.
    pub fn receipt_message(&self, machine_id: &str, submitted: bool, code: &str) -> String {
        if !submitted {
            return String::new();
        }
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return code.to_string();
        };
        let Some(student) = session.student(machine_id) else {
            return code.to_string();
        };
        if session.practical.enabled {
            return "Máy giáo viên đã nhận phần lý thuyết. Phần thực hành sẽ được thu và kiểm tra đủ file; điểm cuối do thầy cô chấm tiêu chí.".to_string();
        }
        if !session.show_score {
            return "Máy giáo viên đã nhận và chốt bài của em.".to_string();
        }
        let g = grade_student(session, student);
        let mut msg = format!(
            "Điểm phần chấm tự động: {}/{} điểm (thang 10: {:.2}).",
            milli_json(g.auto_milli),
            milli_json(g.max_milli),
            score10(g.auto_milli, g.max_milli)
        );
        if !g.pending_qids.is_empty() {
            msg.push_str(&format!(
                " Còn {} câu tự luận chờ thầy cô chấm.",
                g.pending_qids.len()
            ));
        }
        msg
    }

    /// Gia hạn thêm `mins` phút. Ca đã hết giờ thì mở lại thành đang chạy
    /// tính từ hiện tại; ca đã kết thúc thì không gia hạn được.
    pub fn extend(&self, mins: u32) -> Result<(), String> {
        if mins == 0 || mins > MAX_DURATION_MINS {
            return Err(format!(
                "Số phút gia hạn phải từ 1 đến {MAX_DURATION_MINS}."
            ));
        }
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(
                    "Ca đang chờ mở/phòng chờ, chưa tính giờ nên không gia hạn được. Thầy bắt đầu ca trước nhé."
                        .to_string(),
                );
            }
            if matches!(
                session.state,
                SessionState::Closing | SessionState::Finished
            ) {
                return Err(
                    "Ca kiểm tra đang đóng/đã kết thúc, không gia hạn được nữa.".to_string()
                );
            }
            let now = now_unix();
            if session.state == SessionState::Paused {
                session.paused_remaining_secs += mins as i64 * 60;
            } else {
                session.ends_unix = session.ends_unix.max(now) + mins as i64 * 60;
                session.state = SessionState::Running;
            }
            Ok(())
        })
    }

    /// Kết thúc ca hai pha: chuyển sang Closing và yêu cầu thu mọi máy
    /// chưa đủ; chỉ Finished khi mọi máy đã nộp lý thuyết và thực hành
    /// đã thu/kiểm chứng đủ. `force=true` là giáo viên ép kết thúc sau
    /// cảnh báo còn máy chưa thu đủ (mở khóa, giữ bản học sinh).
    /// Trả `(đã_finished, số_máy_chưa_đủ)`.
    pub fn finish(&self, force: bool) -> Result<(bool, usize), String> {
        let mut result = (false, 0usize);
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(if session.lobby_open {
                    "Phòng chờ đang mở: thầy đóng phòng chờ hoặc bắt đầu ca đồng loạt, chưa kết thúc ca chờ được."
                        .to_string()
                } else {
                    "Ca đang chờ mở, chưa bắt đầu nên không kết thúc được. Thầy mở phòng chờ/bắt đầu ca hoặc chọn ca khác."
                        .to_string()
                });
            }
            if session.state == SessionState::Finished {
                result = (true, 0);
                return Ok(());
            }
            if session.state == SessionState::Closing && !force {
                result = (
                    false,
                    session
                        .roster
                        .iter()
                        .filter(|student| !student_fully_collected(session, student))
                        .count(),
                );
                return Ok(());
            }
            for student in &mut session.roster {
                if !student.submitted {
                    student.collect_requested = true;
                }
                if session.practical.enabled && !practical_verified(student) {
                    student.practical_collect_requested = true;
                }
            }
            let pending = session
                .roster
                .iter()
                .filter(|student| !student_fully_collected(session, student))
                .count();
            if force || pending == 0 {
                session.state = SessionState::Finished;
                if force && pending > 0 {
                    let practical_enabled = session.practical.enabled;
                    for student in &mut session.roster {
                        if !student.submitted
                            || practical_enabled && !practical_verified(student)
                        {
                            student.events.push((
                                now_unix(),
                                "force-finish".to_string(),
                                "Giáo viên ép kết thúc ca khi bài chưa thu/kiểm chứng đủ; bản trên máy học sinh được giữ nguyên".to_string(),
                            ));
                        }
                    }
                }
                result = (true, pending);
            } else {
                session.state = SessionState::Closing;
                result = (false, pending);
            }
            Ok(())
        })?;
        Ok(result)
    }

    /// Tạm dừng ca thi (đợt 2): đóng băng đồng hồ, khóa nhập liệu trên
    /// máy học sinh. Bài đã làm giữ nguyên.
    pub fn pause(&self) -> Result<i64, String> {
        let mut remaining = 0i64;
        self.mutate_session(|session| {
            if session.state != SessionState::Running {
                return Err("Chỉ tạm dừng được ca đang làm bài.".to_string());
            }
            remaining = session.remaining_secs(now_unix());
            session.paused_remaining_secs = remaining;
            session.state = SessionState::Paused;
            Ok(())
        })?;
        Ok(remaining)
    }

    /// Tiếp tục ca đã tạm dừng: đồng hồ chạy lại từ thời gian đóng băng.
    pub fn resume(&self) -> Result<i64, String> {
        let mut remaining = 0i64;
        self.mutate_session(|session| {
            if session.state != SessionState::Paused {
                return Err("Ca kiểm tra không ở trạng thái tạm dừng.".to_string());
            }
            remaining = session.paused_remaining_secs.max(0);
            session.ends_unix = now_unix() + remaining;
            session.state = SessionState::Running;
            Ok(())
        })?;
        Ok(remaining)
    }

    /// Ca có đang tạm dừng không + thời gian còn lại đóng băng.
    pub fn paused_remaining(&self) -> Option<i64> {
        let inner = self.lock();
        inner.session.as_ref().and_then(|s| {
            if s.state == SessionState::Paused {
                Some(s.paused_remaining_secs.max(0))
            } else {
                None
            }
        })
    }

    /// Pha 1 chuyển máy: kiểm tra và ghi yêu cầu chờ thu/kiểm chứng máy
    /// cũ. Chưa đổi danh sách lớp, máy cũ vẫn nộp được.
    pub fn begin_transfer(
        &self,
        from_machine: &str,
        to_machine: &str,
        reason: &str,
    ) -> Result<String, String> {
        let to_machine = to_machine.trim();
        if to_machine.is_empty() {
            return Err("Thầy chọn máy đích để chuyển bài sang.".to_string());
        }
        if from_machine == to_machine {
            return Err("Máy đích trùng máy hiện tại.".to_string());
        }
        let mut student_name = String::new();
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(
                    "Ca đang chờ/phòng chờ: thầy dùng gán/chuyển máy trong mục Phòng chờ, chưa chuyển bài được vì chưa phát đề."
                        .to_string(),
                );
            }
            if matches!(session.state, SessionState::Closing | SessionState::Finished) {
                return Err("Ca kiểm tra đang đóng/đã kết thúc, không chuyển máy được.".to_string());
            }
            if session.pending_transfer.is_some() {
                return Err("Đang có một lượt chuyển máy chờ thu máy cũ; thầy chờ lượt đó xong hoặc hủy trước.".to_string());
            }
            if session.roster.iter().any(|r| r.machine_id == to_machine) {
                return Err(format!(
                    "Máy {to_machine} đã gán cho học sinh khác trong ca này. Thầy chọn máy trống khác."
                ));
            }
            let practical_enabled = session.practical.enabled;
            let student = session.student_mut(from_machine).ok_or_else(|| {
                format!("Máy {from_machine} không nằm trong danh sách lớp của ca này.")
            })?;
            if student.submitted
                && (!practical_enabled || practical_verified(student))
            {
                return Err(
                    "Học sinh đã nộp đủ bài nên không chuyển máy; thầy mở lại bài trước nếu cần làm tiếp."
                        .to_string(),
                );
            }
            student_name = student.name.clone();
            let was_submitted = student.submitted;
            if !student.submitted {
                student.collect_requested = true;
            }
            if practical_enabled && !practical_verified(student) {
                student.practical_collect_requested = true;
            }
            student.events.push((
                now_unix(),
                "transfer-begin".to_string(),
                format!(
                    "Bắt đầu chuyển bài sang máy {to_machine}: đang thu/kiểm chứng bài mới nhất trên máy cũ{}",
                    if reason.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", reason.trim())
                    }
                ),
            ));
            session.pending_transfer = Some((
                from_machine.to_string(),
                to_machine.to_string(),
                reason.trim().to_string(),
                now_unix(),
                was_submitted,
            ));
            Ok(())
        })?;
        Ok(student_name)
    }

    pub fn transfer_ready(&self, from_machine: &str) -> bool {
        let inner = self.lock();
        match &inner.session {
            Some(session) => {
                session
                    .pending_transfer
                    .as_ref()
                    .map(|(from, _, _, _, _)| from == from_machine)
                    .unwrap_or(false)
                    && session
                        .student(from_machine)
                        .map(|student| student_fully_collected(session, student))
                        .unwrap_or(false)
            }
            None => false,
        }
    }

    pub fn cancel_transfer(&self, from_machine: &str) -> Result<(), String> {
        self.mutate_session(|session| {
            let was_submitted = session
                .pending_transfer
                .as_ref()
                .filter(|(from, _, _, _, _)| from == from_machine)
                .map(|(_, _, _, _, was)| *was);
            if let Some(was_submitted) = was_submitted {
                session.pending_transfer = None;
                let practical_enabled = session.practical.enabled;
                if let Some(student) = session.student_mut(from_machine) {
                    // Chỉ mở lại bài niêm phong vì chuyển máy. Bài đã
                    // nộp từ trước khi chuyển (chờ thu thực hành) phải
                    // giữ nguyên đã nộp + điểm chấm tay khi hủy chuyển.
                    if !was_submitted {
                        student.submitted = false;
                        student.submitted_unix = None;
                        clear_manual_scores(student);
                    }
                    student.collect_requested = false;
                    student.practical_collect_requested = false;
                    if practical_enabled && !was_submitted {
                        student.practical_status = "reopened".to_string();
                        student.practical_warning.clear();
                        student.practical_message =
                            "Chuyển máy đã hủy; học sinh làm tiếp trên máy cũ".to_string();
                    }
                    student.events.push((
                        now_unix(),
                        "transfer-cancel".to_string(),
                        "Chuyển máy bị hủy trước khi chốt; bài mở lại trên máy cũ".to_string(),
                    ));
                }
            }
            Ok(())
        })
    }

    /// Pha 2 chuyển máy: chỉ chốt khi máy cũ đã thu/kiểm chứng đủ, trừ
    /// `force=true` khi máy cũ hỏng và giáo viên chấp nhận khôi phục tới
    /// lần sao lưu cuối.
    pub fn commit_transfer(
        &self,
        from_machine: &str,
        to_machine: &str,
        reason: &str,
        force: bool,
    ) -> Result<String, String> {
        let mut student_name = String::new();
        self.mutate_session(|session| {
            if matches!(session.state, SessionState::Closing | SessionState::Finished) {
                return Err("Ca kiểm tra đang đóng/đã kết thúc, không chuyển máy được.".to_string());
            }
            if session.roster.iter().any(|r| r.machine_id == to_machine) {
                return Err(format!(
                    "Máy {to_machine} đã gán cho học sinh khác trong ca này. Thầy chọn máy trống khác."
                ));
            }
            let practical_enabled = session.practical.enabled;
            let ready = session
                .student(from_machine)
                .map(|student| student_fully_collected(session, student))
                .unwrap_or(false);
            if !ready && !force {
                return Err(
                    "Bài trên máy cũ chưa thu/kiểm chứng đủ nên chưa chốt chuyển máy.".to_string(),
                );
            }
            let student = session.student_mut(from_machine).ok_or_else(|| {
                format!("Máy {from_machine} không nằm trong danh sách lớp của ca này.")
            })?;
            student_name = student.name.clone();
            let (old_essay, old_practical) = clear_manual_scores(student);
            student.machine_id = to_machine.to_string();
            student.seq = 0;
            student.submitted = false;
            student.submitted_unix = None;
            student.collect_requested = false;
            student.practical_collect_requested = false;
            student.practical_evaluation = None;
            if practical_enabled {
                student.practical_status = "reopened".to_string();
                student.practical_warning.clear();
                student.practical_message = if ready {
                    "Đã chuyển máy sau khi thu/kiểm chứng đủ bài máy cũ; bản mới nhất sẽ khôi phục sang máy mới".to_string()
                } else {
                    "Giáo viên ép chuyển máy khi máy cũ chưa thu đủ; chỉ khôi phục tới bản sao lưu mới nhất trên máy giáo viên".to_string()
                };
            }
            student.last_seen_unix = None;
            student.events.push((
                now_unix(),
                "transfer".to_string(),
                format!(
                    "Đã chốt chuyển bài từ máy {from_machine} sang máy {to_machine}{}; điểm chấm tay cũ đã xóa để chấm lại (tự luận {}, thực hành {}){}",
                    if force && !ready { " (ép chuyển, máy cũ chưa thu đủ)" } else { "" },
                    milli_json(old_essay),
                    milli_json(old_practical),
                    if reason.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", reason.trim())
                    }
                ),
            ));
            session.pending_transfer = None;
            Ok(())
        })?;
        Ok(student_name)
    }

    /// Mở lại bài của một máy đã nộp để học sinh sửa/nộp lại. Ca đã hết
    /// giờ/kết thúc thì ca chạy lại với tối thiểu [`REOPEN_MIN_SECS`] giây.
    pub fn reopen(&self, machine_id: &str) -> Result<(), String> {
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(
                    "Ca đang chờ/phòng chờ, chưa phát đề nên không mở lại bài được."
                        .to_string(),
                );
            }
            let practical_enabled = session.practical.enabled;
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            student.submitted = false;
            student.submitted_unix = None;
            student.collect_requested = false;
            student.practical_collect_requested = false;
            let (old_essay, old_practical) = clear_manual_scores(student);
            student.practical_evaluation = None;
            if practical_enabled {
                student.practical_status = "reopened".to_string();
                student.practical_warning.clear();
                student.practical_message =
                    "Giáo viên đã mở lại bài; bản thực hành đã thu sẽ được khôi phục nếu bản trên máy đã xóa"
                        .to_string();
            }
            student.events.push((
                now_unix(),
                "reopen".to_string(),
                format!(
                    "Giáo viên mở lại bài trên máy {machine_id} để sửa/nộp lại; điểm chấm tay cũ đã xóa để chấm lại (tự luận {}, thực hành {})",
                    milli_json(old_essay),
                    milli_json(old_practical)
                ),
            ));
            if session.state == SessionState::Paused {
                session.paused_remaining_secs =
                    session.paused_remaining_secs.max(REOPEN_MIN_SECS);
            } else if session.state != SessionState::Running {
                session.state = SessionState::Running;
                session.ends_unix = session.ends_unix.max(now_unix() + REOPEN_MIN_SECS);
            }
            Ok(())
        })
    }

    /// Đánh dấu yêu cầu thu bài một máy; lan_server đọc
    /// [`ExamManager::collect_requested_machines`] để gửi lệnh niêm phong.
    pub fn collect_one(&self, machine_id: &str) -> Result<(), String> {
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(
                    "Ca đang chờ/phòng chờ, chưa phát đề nên không thu bài được.".to_string(),
                );
            }
            let practical_enabled = session.practical.enabled;
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            if !student.submitted {
                student.collect_requested = true;
            }
            if practical_enabled && student.practical_status != "deleted" {
                student.practical_collect_requested = true;
            }
            Ok(())
        })
    }

    /// Đánh dấu yêu cầu thu bài mọi máy chưa nộp (nút "Thu cả lớp").
    pub fn collect_all(&self) -> Result<(), String> {
        self.mutate_session(|session| {
            if session.state == SessionState::Waiting {
                return Err(
                    "Ca đang chờ/phòng chờ, chưa phát đề nên không thu bài được.".to_string(),
                );
            }
            let practical_enabled = session.practical.enabled;
            for student in &mut session.roster {
                if student.is_absent_or_exempt() {
                    continue;
                }
                if !student.submitted {
                    student.collect_requested = true;
                }
                if practical_enabled && !practical_verified(student) {
                    student.practical_collect_requested = true;
                }
            }
            Ok(())
        })
    }

    /// Các máy đang chờ lệnh thu bài (đã bấm thu, chưa niêm phong về).
    pub fn collect_requested_machines(&self) -> Vec<String> {
        let inner = self.lock();
        match &inner.session {
            Some(session) => session
                .roster
                .iter()
                .filter(|s| {
                    s.collect_requested
                        && !s.submitted
                        && !s.is_absent_or_exempt()
                        && !s.machine_id.is_empty()
                })
                .map(|s| s.machine_id.clone())
                .collect(),
            None => Vec::new(),
        }
    }

    /// Ca đang chạy có yêu cầu khóa Internet không (để lan_server áp dụng
    /// và gỡ khi ca kết thúc).
    pub fn active_lock_internet(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        inner
            .session
            .as_ref()
            .map(|s| {
                s.lock_internet
                    && (matches!(
                        s.state,
                        SessionState::Running | SessionState::Paused | SessionState::Closing
                    ) || s.state == SessionState::Expired
                        && s.roster
                            .iter()
                            .any(|student| !student_fully_collected(s, student)))
            })
            .unwrap_or(false)
    }

    /// Chuyển ca đang chạy sang hết giờ nếu đã qua `ends_unix`.
    /// Trả `true` đúng lần chuyển trạng thái đó. Chuyển trạng thái
    /// đồng thời đặt cờ `expire_broadcast_pending` bền vững, nên nơi
    /// gọi bỏ qua giá trị trả về (nộp bài đúng giây hết giờ, xem trạng
    /// thái, đồng bộ khóa...) cũng không làm mất lệnh thu bài: luồng
    /// nền phía máy giáo viên sẽ phát lệnh theo cờ đó.
    pub fn expire_if_needed(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner)
    }

    /// Lệnh thu bài hết giờ còn chờ phát không (tự chuyển hết giờ
    /// trước khi trả lời, không phụ thuộc panel Kiểm tra có poll
    /// trạng thái hay không).
    pub fn expire_broadcast_pending(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        inner
            .session
            .as_ref()
            .map(|s| s.state == SessionState::Expired && s.expire_broadcast_pending)
            .unwrap_or(false)
    }

    /// Nhận quyền phát lệnh thu bài hết giờ đúng một luồng tại một
    /// thời điểm. Trả `false` khi không còn chờ phát hoặc luồng khác
    /// đang phát, để không phát trùng.
    pub fn claim_expire_broadcast(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let pending = inner
            .session
            .as_ref()
            .map(|s| s.state == SessionState::Expired && s.expire_broadcast_pending)
            .unwrap_or(false);
        if !pending || inner.expire_broadcast_in_flight {
            return false;
        }
        inner.expire_broadcast_in_flight = true;
        true
    }

    /// Kết thúc một đợt phát lệnh thu bài hết giờ đã claim: phát
    /// thành công tới các máy đang kết nối thì xóa cờ chờ (lưu bền
    /// vững) để không phát trùng vô hạn; phát lỗi thì giữ cờ để
    /// luồng nền thử lại. Máy ngoại tuyến không tính là lỗi: máy đó
    /// vẫn giữ `collect_requested` và được thu khi kết nối lại.
    pub fn claim_expire_collect(&self, session_id: &str, machine_id: &str, kind: &str) -> bool {
        let mut inner = self.lock();
        inner.expire_collect_claimed.insert((
            session_id.to_string(),
            machine_id.to_string(),
            kind.to_string(),
        ))
    }
    pub fn release_expire_collect(&self, session_id: &str, machine_id: &str, kind: &str) {
        let mut inner = self.lock();
        inner.expire_collect_claimed.remove(&(
            session_id.to_string(),
            machine_id.to_string(),
            kind.to_string(),
        ));
    }
    pub fn finish_expire_broadcast(&self, success: bool) {
        let mut inner = self.lock();
        inner.expire_broadcast_in_flight = false;
        if !success {
            return;
        }
        if let Some(session) = &mut inner.session {
            if session.expire_broadcast_pending {
                session.expire_broadcast_pending = false;
                let session = inner.session.clone();
                if let Err(e) = persist_session(&inner.data_dir, session.as_ref()) {
                    eprintln!("[exam] Không lưu được trạng thái đã phát lệnh thu bài hết giờ: {e}");
                }
            }
        }
    }

    /// Máy cần nhận lệnh thu khi hết giờ trong đúng phòng `room_name`:
    /// `(machine_id, session_id, thu_lý_thuyết, thu_thực_hành)`. Chỉ
    /// máy chưa nộp/chưa thu đủ mới có mặt, nên máy đã nộp đúng giây
    /// hết giờ không bị thu lại và máy còn lại vẫn nhận lệnh.
    pub fn expire_collect_targets(&self, room_name: &str) -> Vec<(String, String, bool, bool)> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        if session.state != SessionState::Expired || !session.matches_room(room_name) {
            return Vec::new();
        }
        session
            .roster
            .iter()
            .filter_map(|student| {
                let theory = student.collect_requested && !student.submitted;
                let practical = session.practical.enabled
                    && student.practical_collect_requested
                    && !practical_verified(student);
                (theory || practical).then(|| {
                    (
                        student.machine_id.clone(),
                        session.id.clone(),
                        theory,
                        practical,
                    )
                })
            })
            .collect()
    }

    /// Chỉ dùng trong kiểm thử: đặt lại mốc hết giờ của ca hiện tại
    /// (ví dụ lùi về quá khứ để mô phỏng hết giờ mà không chờ thật).
    #[cfg(test)]
    pub fn set_session_ends_unix_for_test(&self, ends_unix: i64) {
        let mut inner = self.lock();
        if let Some(session) = &mut inner.session {
            session.ends_unix = ends_unix;
        }
    }

    /// Sửa ca trên bản sao, lưu đĩa rồi mới thay vào bộ nhớ.
    fn mutate_session<F>(&self, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut Session) -> Result<(), String>,
    {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Err("Hiện không có ca kiểm tra nào.".to_string());
        };
        let mut next = session.clone();
        f(&mut next)?;
        // Ca rời trạng thái hết giờ (gia hạn/mở lại/kết thúc) thì đợt
        // thu bài hết giờ không còn cần phát nữa; đường kết thúc ca tự
        // phát lệnh thu/mở khóa của nó. Ca vẫn hết giờ thì giữ cờ.
        if next.state != SessionState::Expired {
            next.expire_broadcast_pending = false;
        }
        persist_session(&inner.data_dir, Some(&next))?;
        inner.session = Some(next);
        upsert_usage_locked(&mut inner);
        Ok(())
    }

    // ---------- Nhật ký vi phạm (đợt 2) ----------

    /// Ghi một sự kiện vi phạm máy học sinh báo về. Không tự hủy bài,
    /// không trừ điểm — giáo viên xem nhật ký và xử lí.
    pub fn record_violation(
        &self,
        machine_id: &str,
        session_id: &str,
        kind_code: u8,
        detail: &str,
        active_app: &str,
        window_title: &str,
    ) -> Result<(), String> {
        self.mutate_session(|session| {
            if session.id != session_id {
                return Err("Sự kiện vi phạm thuộc ca kiểm tra khác, đã bỏ qua.".to_string());
            }
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            let repeat = student
                .violations
                .iter()
                .filter(|v| v.kind_code == kind_code)
                .count();
            student.violations.push(Violation {
                id: new_id("vio"),
                unix: now_unix(),
                kind_code,
                severity: violation_severity(kind_code, repeat),
                detail: detail.chars().take(400).collect(),
                active_app: active_app.chars().take(200).collect(),
                window_title: window_title.chars().take(300).collect(),
                status: "new".to_string(),
                teacher_note: String::new(),
                handled_unix: None,
            });
            if kind_code == 1 {
                student.focus = student
                    .violations
                    .iter()
                    .filter(|v| v.kind_code == 1)
                    .count() as u32;
            }
            Ok(())
        })
    }

    /// Nhật ký vi phạm toàn ca, mới nhất trước:
    /// `{ok, items:[{id,machine_id,student_id,name,unix,time_text,kind_code,
    /// label,severity,detail,active_app,window_title,status,teacher_note,
    /// handled_unix}]}`.
    pub fn violations_json(&self) -> String {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"items\":[]}".to_string();
        };
        let mut rows: Vec<(i64, String)> = Vec::new();
        for student in &session.roster {
            for v in &student.violations {
                rows.push((
                    v.unix,
                    format!(
                        "{{\"id\":{},\"machine_id\":{},\"student_id\":{},\"name\":{},\
                         \"unix\":{},\"time_text\":{},\"kind_code\":{},\"label\":{},\
                         \"severity\":{},\"detail\":{},\"active_app\":{},\
                         \"window_title\":{},\"status\":{},\"teacher_note\":{},\
                         \"handled_unix\":{}}}",
                        jstr(&v.id),
                        jstr(&student.machine_id),
                        jstr(&student.student_id),
                        jstr(&student.name),
                        v.unix,
                        jstr(&fmt_unix_vn(v.unix)),
                        v.kind_code,
                        jstr(violation_label(v.kind_code)),
                        v.severity,
                        jstr(&v.detail),
                        jstr(&v.active_app),
                        jstr(&v.window_title),
                        jstr(&v.status),
                        jstr(&v.teacher_note),
                        jopt_i64(v.handled_unix)
                    ),
                ));
            }
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0));
        format!(
            "{{\"ok\":true,\"items\":[{}]}}",
            rows.into_iter()
                .map(|(_, r)| r)
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    /// Giáo viên xử lí một vi phạm: status reviewed|confirmed|dismissed
    /// kèm ghi chú. Không ảnh hưởng điểm/bài làm.
    pub fn handle_violation(
        &self,
        machine_id: &str,
        violation_id: &str,
        status: &str,
        note: &str,
    ) -> Result<(), String> {
        if !matches!(status, "reviewed" | "confirmed" | "dismissed" | "new") {
            return Err("Trạng thái xử lí vi phạm không hợp lệ.".to_string());
        }
        self.mutate_session(|session| {
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            let violation = student
                .violations
                .iter_mut()
                .find(|v| v.id == violation_id)
                .ok_or_else(|| "Không tìm thấy sự kiện vi phạm này.".to_string())?;
            violation.status = status.to_string();
            violation.teacher_note = note.chars().take(500).collect();
            violation.handled_unix = Some(now_unix());
            Ok(())
        })
    }

    // ---------- Sửa đáp án + chấm lại (đợt 2) ----------

    /// Câu hỏi của ca hiện tại kèm đáp án (chỉ máy giáo viên) để sửa đáp
    /// án/thống kê: `{ok, questions:[{id,kind,text,options,right_options,
    /// group_id,correct,points_milli}], groups, key_history}`.
    pub fn session_questions_json(&self) -> String {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"questions\":[],\"groups\":[],\"key_history\":[]}".to_string();
        };
        let questions: Vec<String> = session
            .exam
            .questions
            .iter()
            .map(|q| {
                let opts = |list: &[(String, String)]| {
                    list.iter()
                        .map(|(oid, otext)| {
                            format!("{{\"id\":{},\"text\":{}}}", jstr(oid), jstr(otext))
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                format!(
                    "{{\"id\":{},\"kind\":{},\"text\":{},\"options\":[{}],\
                     \"right_options\":[{}],\"group_id\":{},\"correct\":[{}],\
                     \"correct_text\":{},\"points_milli\":{}}}",
                    jstr(&q.id),
                    jstr(kind_str(&q.kind)),
                    jstr(&q.text),
                    opts(&q.options),
                    opts(&q.right_options),
                    jstr(&q.group_id),
                    q.correct
                        .iter()
                        .map(|c| jstr(c))
                        .collect::<Vec<_>>()
                        .join(","),
                    jstr(&describe_correct(q)),
                    q.points_milli
                )
            })
            .collect();
        let groups: Vec<String> = session
            .exam
            .groups
            .iter()
            .map(|g| format!("{{\"id\":{},\"text\":{}}}", jstr(&g.id), jstr(&g.text)))
            .collect();
        let history: Vec<String> = session
            .key_history
            .iter()
            .map(|h| {
                format!(
                    "{{\"unix\":{},\"time_text\":{},\"qid\":{},\"old_correct\":[{}],\
                     \"new_correct\":[{}],\"reason\":{},\"changed_students\":{}}}",
                    h.unix,
                    jstr(&fmt_unix_vn(h.unix)),
                    jstr(&h.qid),
                    h.old_correct
                        .iter()
                        .map(|c| jstr(c))
                        .collect::<Vec<_>>()
                        .join(","),
                    h.new_correct
                        .iter()
                        .map(|c| jstr(c))
                        .collect::<Vec<_>>()
                        .join(","),
                    jstr(&h.reason),
                    h.scores.iter().filter(|(_, old, new)| old != new).count()
                )
            })
            .collect();
        format!(
            "{{\"ok\":true,\"questions\":[{}],\"groups\":[{}],\"key_history\":[{}]}}",
            questions.join(","),
            groups.join(","),
            history.join(",")
        )
    }

    /// Sửa đáp án một câu sau thi và chấm lại toàn lớp, giữ lịch sử điểm
    /// cũ/mới từng học sinh + lí do + thời điểm. `correct_text` theo loại
    /// câu: MCQ `C`, Multi `A, C`, Đúng/Sai `1,0,1,0` (hoặc D,S,D,S),
    /// điền khuyết các chỗ ngăn `;` (đáp án thay thế ngăn `|`),
    /// ghép nối `1=b, 2=a`, tự luận là gợi ý chấm mới.
    pub fn correct_answer(
        &self,
        qid: &str,
        correct_text: &str,
        reason: &str,
    ) -> Result<String, String> {
        if reason.trim().is_empty() {
            return Err("Thầy ghi lí do sửa đáp án để lưu lịch sử phúc khảo.".to_string());
        }
        let mut summary = String::new();
        self.mutate_session(|session| {
            let question = session
                .exam
                .questions
                .iter()
                .find(|q| q.id == qid)
                .cloned()
                .ok_or_else(|| "Không tìm thấy câu hỏi này trong đề của ca.".to_string())?;
            let new_correct = parse_correct_text(&question, correct_text)?;
            if new_correct == question.correct {
                return Err("Đáp án mới trùng đáp án hiện tại, chưa cần chấm lại.".to_string());
            }
            // Kiểm tra đáp án mới hợp lệ trên bản sao đề trước khi áp.
            let mut exam_copy = session.exam.clone();
            exam_copy
                .questions
                .iter_mut()
                .find(|q| q.id == qid)
                .expect("câu hỏi vừa tìm thấy")
                .correct = new_correct.clone();
            let errors = validate_exam(&exam_copy);
            if !errors.is_empty() {
                return Err(errors.join("\n"));
            }
            let old_totals: Vec<(String, i64)> = session
                .roster
                .iter()
                .map(|st| {
                    (
                        st.student_id.clone(),
                        grade_student(session, st).total_milli,
                    )
                })
                .collect();
            let old_correct = question.correct.clone();
            session
                .exam
                .questions
                .iter_mut()
                .find(|q| q.id == qid)
                .expect("câu hỏi vừa tìm thấy")
                .correct = new_correct.clone();
            let scores: Vec<(String, i64, i64)> = session
                .roster
                .iter()
                .zip(&old_totals)
                .map(|(st, (sid, old))| (sid.clone(), *old, grade_student(session, st).total_milli))
                .collect();
            let changed = scores.iter().filter(|(_, old, new)| old != new).count();
            summary = format!(
                "Đã sửa đáp án câu {} và chấm lại: {changed}/{} học sinh thay đổi điểm.",
                qid,
                scores.len()
            );
            session.key_history.push(KeyChange {
                unix: now_unix(),
                qid: qid.to_string(),
                old_correct,
                new_correct,
                reason: reason.trim().chars().take(500).collect(),
                scores,
            });
            Ok(())
        })?;
        Ok(summary)
    }

    // ---------- Thống kê câu hỏi (đợt 2) ----------

    /// Thống kê từng câu: số bài tính, đúng trọn/một phần/sai/bỏ trống,
    /// điểm trung bình, phân bố lựa chọn và đáp án gây nhiễu.
    pub fn stats_json(&self) -> String {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"students_counted\":0,\"questions\":[]}".to_string();
        };
        // Chỉ tính học sinh đã vào bài (có bản lưu hoặc đã nộp).
        let counted: Vec<&StudentState> = session
            .roster
            .iter()
            .filter(|st| st.seq > 0 || st.submitted || st.last_seen_unix.is_some())
            .collect();
        // Chấm mỗi học sinh một lần (trước đây chấm lại toàn bộ bài cho
        // từng câu: O(câu x học sinh x câu)).
        let grades: Vec<_> = counted
            .iter()
            .map(|student| grade(&session.exam, &student.answers))
            .collect();
        let mut rows = Vec::new();
        for (qi, q) in session.exam.questions.iter().enumerate() {
            let mut full = 0usize;
            let mut partial = 0usize;
            let mut wrong = 0usize;
            let mut blank = 0usize;
            let mut earned_sum = 0i64;
            // Phân bố lựa chọn: (mã, nhãn, số chọn, là đáp án đúng)
            let mut distribution: Vec<(String, String, usize, bool)> = Vec::new();
            match q.kind {
                Kind::Mcq | Kind::Multi => {
                    for (oid, otext) in &q.options {
                        distribution.push((
                            oid.clone(),
                            format!("{oid}. {otext}"),
                            0,
                            q.correct.contains(oid),
                        ));
                    }
                }
                Kind::TrueFalse => {
                    for (i, (oid, otext)) in q.options.iter().enumerate() {
                        distribution.push((
                            format!("{oid}:D"),
                            format!("{oid}) {otext} — Đúng"),
                            0,
                            q.correct.get(i).map(|c| c == "1").unwrap_or(false),
                        ));
                        distribution.push((
                            format!("{oid}:S"),
                            format!("{oid}) {otext} — Sai"),
                            0,
                            q.correct.get(i).map(|c| c == "0").unwrap_or(false),
                        ));
                    }
                }
                Kind::Matching => {
                    for (li, (lid, ltext)) in q.options.iter().enumerate() {
                        for (rid, rtext) in &q.right_options {
                            distribution.push((
                                format!("{lid}={rid}"),
                                format!("{lid}. {ltext} → {rtext}"),
                                0,
                                q.correct.get(li).map(|c| c == rid).unwrap_or(false),
                            ));
                        }
                    }
                }
                Kind::Fill | Kind::Essay => {}
            }
            let mut wrong_fill: HashMap<String, usize> = HashMap::new();
            let mut pending = 0usize;
            let mut scored_n = 0usize;
            for (student, g) in counted.iter().zip(&grades) {
                let answer = student.answers.iter().rev().find(|a| a.qid == q.id);
                let (_, auto_earned, _, full_flag) = &g.per_question[qi];
                // Tự luận: điểm giáo viên chấm mới là điểm thật; bài chờ
                // chấm không tính 0/một phần và không vào mẫu số trung
                // bình (trước đây câu tự luận luôn "rất khó" 0%).
                let essay_score = if q.kind == Kind::Essay {
                    student.essay_score(&q.id).map(|(p, _)| p)
                } else {
                    None
                };
                let earned = essay_score.unwrap_or(*auto_earned);
                let answered = answer
                    .map(|a| {
                        a.values.iter().any(|v| !v.trim().is_empty()) || !a.text.trim().is_empty()
                    })
                    .unwrap_or(false);
                if q.kind == Kind::Essay && answered && essay_score.is_none() {
                    pending += 1;
                } else {
                    scored_n += 1;
                    earned_sum += earned;
                }
                if !answered {
                    blank += 1;
                } else if q.kind == Kind::Essay && essay_score.is_none() {
                    // chờ chấm: chỉ đếm pending ở trên
                } else if earned >= q.points_milli && q.points_milli > 0 {
                    full += 1;
                } else if earned > 0 {
                    partial += 1;
                } else {
                    wrong += 1;
                }
                let full_flag = full_flag;
                if let Some(answer) = answer {
                    match q.kind {
                        Kind::Mcq | Kind::Multi => {
                            for v in &answer.values {
                                let id = v.trim().to_ascii_uppercase();
                                if let Some(row) =
                                    distribution.iter_mut().find(|(mid, _, _, _)| *mid == id)
                                {
                                    row.2 += 1;
                                }
                            }
                        }
                        Kind::TrueFalse => {
                            for v in &answer.values {
                                if let Some(row) =
                                    distribution.iter_mut().find(|(mid, _, _, _)| mid == v)
                                {
                                    row.2 += 1;
                                }
                            }
                        }
                        Kind::Matching => {
                            let given = matching_given(q, Some(answer));
                            for (lid, _) in &q.options {
                                let idx = q.options.iter().position(|(id, _)| id == lid);
                                if let Some(g) = idx.and_then(|i| given.get(i)) {
                                    if !g.is_empty() {
                                        let key = format!("{lid}={g}");
                                        if let Some(row) = distribution
                                            .iter_mut()
                                            .find(|(mid, _, _, _)| *mid == key)
                                        {
                                            row.2 += 1;
                                        }
                                    }
                                }
                            }
                        }
                        Kind::Fill => {
                            if *full_flag != Some(true) {
                                let described = describe_answer(q, Some(answer));
                                if described != "(chưa làm)" {
                                    *wrong_fill.entry(described).or_insert(0) += 1;
                                }
                            }
                        }
                        Kind::Essay => {}
                    }
                }
            }
            let n = counted.len();
            let avg_pct = if scored_n > 0 && q.points_milli > 0 {
                (earned_sum as f64 / (scored_n as i64 * q.points_milli) as f64 * 1000.0).round()
                    / 10.0
            } else {
                0.0
            };
            let difficulty = if scored_n == 0 {
                if pending > 0 {
                    "Chờ chấm tự luận"
                } else {
                    "Chưa có dữ liệu"
                }
            } else if avg_pct >= 80.0 {
                "Dễ"
            } else if avg_pct >= 50.0 {
                "Trung bình"
            } else if avg_pct >= 30.0 {
                "Khó"
            } else {
                "Rất khó / cần xem lại đề"
            };
            // Đáp án gây nhiễu: lựa chọn sai được chọn nhiều nhất, cảnh báo
            // khi chọn sai đông hơn hoặc bằng chọn đúng (MCQ/Multi).
            let dist_json: Vec<String> = distribution
                .iter()
                .map(|(id, label, count, is_correct)| {
                    format!(
                        "{{\"id\":{},\"label\":{},\"count\":{},\"is_correct\":{}}}",
                        jstr(id),
                        jstr(label),
                        count,
                        is_correct
                    )
                })
                .collect();
            let mut distractors: Vec<String> = Vec::new();
            if matches!(q.kind, Kind::Mcq | Kind::Multi) && n > 0 {
                let correct_max = distribution
                    .iter()
                    .filter(|(_, _, _, c)| *c)
                    .map(|(_, _, count, _)| *count)
                    .max()
                    .unwrap_or(0);
                for (_, label, count, is_correct) in &distribution {
                    if !is_correct && *count > 0 && (*count >= correct_max || *count * 10 >= n * 3)
                    {
                        distractors.push(format!(
                            "{label} ({count} học sinh chọn — đáp án gây nhiễu mạnh)"
                        ));
                    }
                }
            }
            let mut wrong_fill_rows: Vec<(String, usize)> = wrong_fill.into_iter().collect();
            wrong_fill_rows.sort_by(|a, b| b.1.cmp(&a.1));
            wrong_fill_rows.truncate(5);
            rows.push(format!(
                "{{\"qid\":{},\"index\":{},\"kind\":{},\"text\":{},\"points_milli\":{},\
                 \"counted\":{},\"full\":{},\"partial\":{},\"wrong\":{},\"blank\":{},\"pending\":{},\
                 \"avg_pct\":{},\"difficulty\":{},\"distribution\":[{}],\
                 \"distractors\":[{}],\"top_wrong_fill\":[{}]}}",
                jstr(&q.id),
                qi + 1,
                jstr(kind_str(&q.kind)),
                jstr(&q.text),
                q.points_milli,
                n,
                full,
                partial,
                wrong,
                blank,
                pending,
                avg_pct,
                jstr(difficulty),
                dist_json.join(","),
                distractors
                    .iter()
                    .map(|d| jstr(d))
                    .collect::<Vec<_>>()
                    .join(","),
                wrong_fill_rows
                    .iter()
                    .map(|(text, count)| format!("{{\"text\":{},\"count\":{}}}", jstr(text), count))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        format!(
            "{{\"ok\":true,\"students_counted\":{},\"questions\":[{}]}}",
            counted.len(),
            rows.join(",")
        )
    }

    // ---------- Phiếu phúc khảo (đợt 2) ----------

    /// Phiếu phúc khảo HTML in được của một học sinh: đề (kèm nhóm/ảnh),
    /// đáp án học sinh, đáp án đúng, điểm từng câu, tổng điểm, lịch sử
    /// sửa đáp án/chuyển máy/mở lại và nhật ký vi phạm đã xử lí.
    pub fn appeal_html(&self, machine_id: &str) -> Result<String, String> {
        let session = {
            let inner = self.lock();
            inner
                .session
                .clone()
                .ok_or_else(|| "Hiện không có ca kiểm tra nào.".to_string())?
        };
        Self::appeal_html_for(&session, machine_id)
    }
    fn appeal_html_for(session: &Session, machine_id: &str) -> Result<String, String> {
        let student = session
            .student(machine_id)
            .ok_or_else(|| format!("Máy {machine_id} không nằm trong danh sách lớp của ca này."))?;
        let g = grade(&session.exam, &student.answers);
        let total = grade_student(session, student);
        let render_text = |text: &str| -> String {
            let mut out = html_escape(text).replace('\n', "<br>");
            for image in &session.exam.images {
                let marker = format!("[[IMG:{}]]", image.id);
                let tag = format!(
                    "<img alt=\"Hình minh họa\" style=\"max-width:100%;max-height:360px;display:block;margin:8px auto\" src=\"data:{};base64,{}\">",
                    image.mime, image.data_b64
                );
                out = out.replace(&marker, &tag);
            }
            out
        };
        let mut body = String::new();
        body.push_str(&format!(
            "<h1>Phiếu phúc khảo bài kiểm tra</h1>\
             <p><b>{}</b> · {} · Lớp {} · {}</p>\
             <p>Học sinh: <b>{}</b> ({}) · Máy {} · Trạng thái: {} · \
             Điểm: <b>{:.2}/10</b> ({} / {} điểm, tự luận {} điểm{})</p>",
            html_escape(&session.exam.title),
            html_escape(&session.exam.subject),
            html_escape(&session.class_name),
            html_escape(&fmt_unix_vn(session.started_unix)),
            html_escape(&student.name),
            html_escape(&student.student_id),
            html_escape(&student.machine_id),
            if student.submitted {
                "Đã nộp"
            } else {
                "Chưa nộp"
            },
            score10(total.total_milli, total.max_milli),
            milli_json(total.total_milli),
            milli_json(total.max_milli),
            milli_json(total.essay_milli),
            if total.pending_qids.is_empty() {
                String::new()
            } else {
                format!(", còn {} câu tự luận chờ chấm", total.pending_qids.len())
            }
        ));
        let mut last_group = String::new();
        for (qi, q) in session.exam.questions.iter().enumerate() {
            if !q.group_id.is_empty() && q.group_id != last_group {
                last_group = q.group_id.clone();
                if let Some(group) = session.exam.groups.iter().find(|gr| gr.id == q.group_id) {
                    body.push_str(&format!(
                        "<div class=\"group\"><b>Đoạn văn / dữ kiện dùng chung</b><br>{}</div>",
                        render_text(&group.text)
                    ));
                }
            }
            let answer = student.answers.iter().rev().find(|a| a.qid == q.id);
            let (_, earned, max, full) = &g.per_question[qi];
            let essay_note = student
                .essay_score(&q.id)
                .map(|(points, comment)| {
                    format!(
                        "<br>Điểm tự luận giáo viên chấm: <b>{}</b>{}",
                        milli_json(points),
                        if comment.is_empty() {
                            String::new()
                        } else {
                            format!(" — Nhận xét: {}", html_escape(comment))
                        }
                    )
                })
                .unwrap_or_default();
            let shown_earned = if q.kind == Kind::Essay {
                student.essay_score(&q.id).map(|(p, _)| p).unwrap_or(0)
            } else {
                *earned
            };
            body.push_str(&format!(
                "<div class=\"q\"><p><b>Câu {} ({}) — {}/{} điểm{}</b></p>\
                 <p>{}</p>\
                 <p>Bài làm của học sinh: <b>{}</b></p>\
                 <p>Đáp án đúng: {}{}</p></div>",
                qi + 1,
                q.kind.label_vi(),
                milli_json(shown_earned),
                milli_json(*max),
                if q.kind == Kind::Essay {
                    if student.essay_score(&q.id).is_some() {
                        " · Đã chấm tự luận"
                    } else if answer.map(|a| !a.text.trim().is_empty()).unwrap_or(false) {
                        " · Chờ chấm tự luận"
                    } else {
                        " · Chưa làm"
                    }
                } else {
                    match full {
                        Some(true) => " · Đúng trọn vẹn",
                        Some(false) if shown_earned > 0 => " · Đúng một phần",
                        Some(false) => " · Chưa đúng",
                        None => " · Chờ chấm tự luận",
                    }
                },
                render_text(&q.text),
                html_escape(&describe_answer(q, answer)).replace('\n', "<br>"),
                html_escape(&describe_correct(q)).replace('\n', "<br>"),
                essay_note
            ));
        }
        if session.practical.enabled {
            body.push_str("<h2>Phần thực hành</h2>");
            body.push_str(&format!(
                "<p>Thư mục ca thi: <b>{}</b> · Trạng thái: <b>{}</b> · {}</p>\
                 <p>Lý thuyết quy đổi: <b>{}</b> · Thực hành tự động gợi ý: <b>{}</b> · \
                 Thực hành giáo viên chấm: <b>{}</b> · Tính vào tổng: <b>{}</b>{}</p>",
                html_escape(&session.practical_folder),
                html_escape(&student.practical_status),
                html_escape(&student.practical_message),
                milli_json(total.theory_scaled_milli),
                milli_json(total.practical_auto_milli),
                total
                    .practical_manual_milli
                    .map(milli_json)
                    .unwrap_or_else(|| "chưa chấm đủ".into()),
                milli_json(total.practical_final_milli),
                if total.practical_pending > 0 {
                    " (tạm tính, chờ giáo viên chấm tiêu chí)"
                } else {
                    ""
                }
            ));
            if !student.practical_warning.is_empty() {
                body.push_str(&format!(
                    "<p><b>{}</b></p>",
                    html_escape(&student.practical_warning)
                ));
            }
            if let Some(evaluation) = &student.practical_evaluation {
                if evaluation.inconclusive_checks > 0 {
                    body.push_str(&format!(
                        "<p><b>Có {} kiểm tra tự động không kết luận được</b> — giáo viên mở file chấm tay, không coi là chưa đạt.</p>",
                        evaluation.inconclusive_checks
                    ));
                }
            }
            if !student.practical_files.is_empty() {
                body.push_str("<h3>File đã lưu trên máy giáo viên</h3><ul>");
                for file in &student.practical_files {
                    body.push_str(&format!(
                        "<li>{} — {} byte — SHA-256 {}</li>",
                        html_escape(&file.relative_path),
                        file.size,
                        html_escape(&file.sha256_hex)
                    ));
                }
                body.push_str("</ul>");
            }
            if let Some(evaluation) = &student.practical_evaluation {
                if !evaluation.missing_files.is_empty() {
                    body.push_str(&format!(
                        "<p><b>Thiếu file bắt buộc:</b> {}</p>",
                        html_escape(&evaluation.missing_files.join(", "))
                    ));
                }
                body.push_str(
                    "<h3>Kiểm tra tự động (gợi ý, giáo viên quyết định điểm cuối)</h3><ul>",
                );
                for result in &evaluation.results {
                    body.push_str(&format!(
                        "<li>{} — {} — {}/{} điểm · {}</li>",
                        html_escape(&result.label),
                        result.status.label_vi(),
                        milli_json(result.points_milli),
                        milli_json(result.max_milli),
                        html_escape(&result.detail)
                    ));
                }
                body.push_str("</ul>");
            }
            body.push_str("<h3>Tiêu chí giáo viên chấm</h3><ul>");
            for criterion in &session.practical.criteria {
                let scored = student.practical_score(&criterion.id);
                body.push_str(&format!(
                    "<li>{} — {}/{} điểm{}</li>",
                    html_escape(&criterion.label),
                    scored
                        .map(|(points, _)| milli_json(points))
                        .unwrap_or_else(|| "chưa chấm".into()),
                    milli_json(criterion.max_milli),
                    scored
                        .filter(|(_, comment)| !comment.is_empty())
                        .map(|(_, comment)| format!(" — {}", html_escape(comment)))
                        .unwrap_or_default()
                ));
            }
            body.push_str("</ul>");
        }
        if !session.key_history.is_empty() {
            body.push_str("<h2>Lịch sử sửa đáp án và chấm lại</h2><ul>");
            for h in &session.key_history {
                let mine = h
                    .scores
                    .iter()
                    .find(|(sid, _, _)| sid == &student.student_id);
                body.push_str(&format!(
                    "<li>{} — Câu {}: đáp án {} → {} · Lí do: {}{}</li>",
                    html_escape(&fmt_unix_vn(h.unix)),
                    html_escape(&h.qid),
                    html_escape(&h.old_correct.join(", ")),
                    html_escape(&h.new_correct.join(", ")),
                    html_escape(&h.reason),
                    mine.map(|(_, old, new)| format!(
                        " · Điểm tổng của học sinh: {} → {}",
                        milli_json(*old),
                        milli_json(*new)
                    ))
                    .unwrap_or_default()
                ));
            }
            body.push_str("</ul>");
        }
        if !student.events.is_empty() {
            body.push_str("<h2>Sự kiện bài làm</h2><ul>");
            for (unix, _, detail) in &student.events {
                body.push_str(&format!(
                    "<li>{} — {}</li>",
                    html_escape(&fmt_unix_vn(*unix)),
                    html_escape(detail)
                ));
            }
            body.push_str("</ul>");
        }
        if !student.violations.is_empty() {
            body.push_str("<h2>Nhật ký vi phạm (giáo viên xử lí, không tự trừ điểm)</h2><ul>");
            for v in &student.violations {
                body.push_str(&format!(
                    "<li>{} — {} (mức {}) · {} · Trạng thái: {}{}</li>",
                    html_escape(&fmt_unix_vn(v.unix)),
                    html_escape(violation_label(v.kind_code)),
                    v.severity,
                    html_escape(&v.detail),
                    html_escape(&v.status),
                    if v.teacher_note.is_empty() {
                        String::new()
                    } else {
                        format!(" · Ghi chú: {}", html_escape(&v.teacher_note))
                    }
                ));
            }
            body.push_str("</ul>");
        }
        body.push_str(
            "<p style=\"margin-top:24px\">Giáo viên ký xác nhận: ______________________</p>",
        );
        Ok(format!(
            "<!DOCTYPE html><html lang=\"vi\"><head><meta charset=\"utf-8\">\
             <title>Phiếu phúc khảo — {}</title><style>\
             body{{font-family:'Segoe UI',Arial,sans-serif;margin:28px;color:#17323c;line-height:1.55}}\
             h1{{font-size:22px}} h2{{font-size:17px;margin-top:26px}}\
             .q{{border:1px solid #cfdde2;border-radius:10px;padding:12px 16px;margin:12px 0;break-inside:avoid}}\
             .group{{background:#fff8e6;border:1px solid #e8c96a;border-radius:10px;padding:12px 16px;margin:14px 0}}\
             @media print{{button{{display:none}}}}\
             </style></head><body>\
             <button onclick=\"window.print()\" style=\"float:right;padding:8px 16px\">In phiếu</button>\
             {}</body></html>",
            html_escape(&student.name),
            body
        ))
    }

    // ---------- Thi thực hành hỗn hợp (đợt 3) ----------

    /// Gói bắt đầu/khôi phục thực hành cho từng máy:
    /// `(machine_id, session_id, config_text, folder, remaining, files)`.
    /// `files` là file dữ liệu ban đầu, hoặc bản sao lưu mới nhất trên máy
    /// giáo viên khi chuyển máy/khôi phục sự cố (kèm file dữ liệu còn thiếu).
    pub fn practical_start_payloads(
        &self,
        only_machine: Option<&str>,
    ) -> Vec<(String, String, String, String, i64, Vec<PracticalFileData>)> {
        self.practical_start_payloads_for_room(None, only_machine)
    }

    /// Như `practical_start_payloads` nhưng chỉ khi ca thuộc đúng
    /// phòng `room_name`: máy phòng khác trùng mã không nhận cấu
    /// hình/file thực hành của ca này.
    pub fn practical_start_payloads_for_room(
        &self,
        room_name: Option<&str>,
        only_machine: Option<&str>,
    ) -> Vec<(String, String, String, String, i64, Vec<PracticalFileData>)> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let data_dir = inner.data_dir.clone();
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        if room_name
            .map(|room| !session.matches_room(room))
            .unwrap_or(false)
        {
            return Vec::new();
        }
        if !session.practical.enabled {
            return Vec::new();
        }
        let remaining = session.remaining_secs(now_unix());
        let config_text = serialize_practical_student_config(&session.practical);
        session
            .roster
            .iter()
            .filter(|student| {
                only_machine
                    .map(|m| m == student.machine_id)
                    .unwrap_or(true)
                    && (!matches!(
                        session.state,
                        SessionState::Closing | SessionState::Finished
                    ) || student.practical_collect_requested
                        || !practical_verified(student))
            })
            .map(|student| {
                let mut files: Vec<PracticalFileData> = Vec::new();
                for stored in &student.practical_files {
                    if stored.size > 64 * 1024 * 1024 {
                        continue;
                    }
                    if let Ok((len, digest)) = hash_file(&data_dir.join(&stored.saved_relative)) {
                        if len == stored.size && digest == stored.sha256_hex {
                            if let Ok(data) = std::fs::read(data_dir.join(&stored.saved_relative)) {
                                files.push(PracticalFileData {
                                    relative_path: stored.relative_path.clone(),
                                    data,
                                });
                            }
                        }
                    }
                }
                for starter in &session.starter_data {
                    if !files
                        .iter()
                        .any(|f| f.relative_path.eq_ignore_ascii_case(&starter.relative_path))
                    {
                        files.push(starter.clone());
                    }
                }
                (
                    student.machine_id.clone(),
                    session.id.clone(),
                    config_text.clone(),
                    session.practical_folder.clone(),
                    remaining,
                    files,
                )
            })
            .collect()
    }

    pub fn record_practical_chunk(
        &self,
        machine_id: &str,
        session_id: &str,
        transfer_id: &str,
        relative_path: &str,
        offset: u64,
        total_size: u64,
        sha256_hex: &str,
        data: &[u8],
    ) -> Result<(), String> {
        use std::io::{Seek, SeekFrom, Write};
        let relative_path = normalize_relative_path(relative_path)?;
        if total_size > qlpm_common::practical::MAX_PRACTICAL_FILE_BYTES
            || offset.saturating_add(data.len() as u64) > total_size
            || data.len() > 2 * 1024 * 1024
        {
            return Err("Đoạn file thực hành vượt giới hạn dung lượng.".into());
        }
        let mut inner = self.lock();
        let now = now_unix();
        let expired_keys: Vec<(String, String, String)> = inner
            .practical_transfers
            .iter()
            .filter(|(_, files)| {
                files
                    .values()
                    .all(|f| now.saturating_sub(f.updated_unix) > 600)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired_keys {
            if let Some(files) = inner.practical_transfers.remove(&key) {
                for assembly in files.values() {
                    let _ = std::fs::remove_file(&assembly.path);
                }
            }
        }
        let data_dir = inner.data_dir.clone();
        let Some(session) = &inner.session else {
            return Err("Hiện không có ca kiểm tra nào.".into());
        };
        if session.id != session_id || !session.practical.enabled {
            return Err("Đoạn file thực hành thuộc ca khác hoặc ca không có thực hành.".into());
        }
        if session.student(machine_id).is_none() {
            return Err(format!(
                "Máy {machine_id} không nằm trong danh sách lớp của ca này."
            ));
        }
        let key = (
            session_id.to_string(),
            machine_id.to_string(),
            transfer_id.to_string(),
        );
        let machine_transfers = inner
            .practical_transfers
            .keys()
            .filter(|(_, m, _)| m == machine_id)
            .count();
        if machine_transfers >= 2 && !inner.practical_transfers.contains_key(&key) {
            return Err("Máy học sinh có quá nhiều lượt thu thực hành chưa hoàn tất.".into());
        }
        let current_total: u64 = inner
            .practical_transfers
            .get(&key)
            .map(|files| files.values().map(|f| f.total_size).sum())
            .unwrap_or(0);
        let existing = inner
            .practical_transfers
            .get(&key)
            .and_then(|files| files.get(&relative_path))
            .map(|f| f.total_size)
            .unwrap_or(0);
        if current_total - existing + total_size > qlpm_common::practical::MAX_PRACTICAL_TOTAL_BYTES
        {
            return Err("Tổng file thực hành của một học sinh vượt giới hạn 128 MB.".into());
        }
        let global_total: u64 = inner
            .practical_transfers
            .values()
            .flat_map(|files| files.values().map(|f| f.total_size))
            .sum();
        if global_total - existing + total_size > 1024 * 1024 * 1024 {
            return Err(
                "Máy giáo viên đang thu quá nhiều file lớn cùng lúc; thầy thu theo đợt nhỏ hơn."
                    .into(),
            );
        }
        let files = inner.practical_transfers.entry(key).or_default();
        if files.len() >= qlpm_common::practical::MAX_PRACTICAL_FILES
            && !files.contains_key(&relative_path)
        {
            return Err("Quá nhiều file thực hành trong một lượt thu.".into());
        }
        if !files.contains_key(&relative_path) {
            let digest = hex_encode(&qlpm_common::crypto::sha256(relative_path.as_bytes()));
            let path = data_dir
                .join("exam_practical_incoming")
                .join(safe_path_component(session_id))
                .join(safe_path_component(machine_id))
                .join(safe_path_component(transfer_id))
                .join(format!("{digest}.part"));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Không tạo được thư mục thu tạm: {e}"))?;
            }
            let file = std::fs::File::create(&path)
                .map_err(|e| format!("Không tạo được file thu tạm: {e}"))?;
            file.set_len(total_size)
                .map_err(|e| format!("Không cấp phát được file thu tạm: {e}"))?;
            files.insert(
                relative_path.clone(),
                PracticalAssembly {
                    total_size,
                    sha256_hex: sha256_hex.to_string(),
                    path,
                    ranges: Vec::new(),
                    updated_unix: now,
                },
            );
        }
        let assembly = files
            .get_mut(&relative_path)
            .expect("vừa tạo assembly thực hành");
        if assembly.total_size != total_size || assembly.sha256_hex != sha256_hex {
            return Err("Đoạn file thực hành không khớp manifest/kích thước trước đó.".into());
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&assembly.path)
            .map_err(|e| format!("Không mở được file thu tạm: {e}"))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| format!("Không ghi được đoạn file thực hành: {e}"))?;
        file.write_all(data)
            .map_err(|e| format!("Không ghi được đoạn file thực hành: {e}"))?;
        add_range(&mut assembly.ranges, offset, offset + data.len() as u64);
        assembly.updated_unix = now;
        Ok(())
    }

    pub fn record_practical_manifest(
        &self,
        machine_id: &str,
        session_id: &str,
        transfer_id: &str,
        kind: u8,
        agent_complete: bool,
        files_text: &str,
        agent_message: &str,
    ) -> Result<PracticalRecordOutcome, String> {
        let mut manifest: Vec<(String, u64, String)> = Vec::new();
        for line in files_text.lines().filter(|l| !l.trim().is_empty()) {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() != 3 {
                return Err("Manifest file thực hành sai định dạng.".into());
            }
            manifest.push((
                normalize_relative_path(fields[0])?,
                fields[1]
                    .parse()
                    .map_err(|_| "Manifest file thực hành sai dung lượng.")?,
                fields[2].trim().to_string(),
            ));
        }
        if !(1..=3).contains(&kind) {
            return Err("Loại lượt thu thực hành không hợp lệ.".into());
        }
        if manifest.len() > qlpm_common::practical::MAX_PRACTICAL_FILES {
            return Err("Manifest file thực hành có quá nhiều file.".into());
        }
        {
            let mut seen = std::collections::HashSet::new();
            for (path, _, _) in &manifest {
                if !seen.insert(path.to_ascii_lowercase()) {
                    return Err(format!(
                        "Manifest file thực hành bị trùng đường dẫn: {path}"
                    ));
                }
            }
        }
        let total: u64 = manifest
            .iter()
            .try_fold(0u64, |acc, (_, size, _)| acc.checked_add(*size))
            .ok_or_else(|| "Manifest file thực hành tràn dung lượng.".to_string())?;
        if total > qlpm_common::practical::MAX_PRACTICAL_TOTAL_BYTES {
            return Err("Tổng file thực hành vượt giới hạn 128 MB.".into());
        }
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let data_dir = inner.data_dir.clone();
        let Some(session) = inner.session.clone() else {
            return Err("Hiện không có ca kiểm tra nào.".into());
        };
        if session.id != session_id || !session.practical.enabled {
            return Err("Manifest thực hành thuộc ca khác hoặc ca không có thực hành.".into());
        }
        let student = session
            .student(machine_id)
            .ok_or_else(|| format!("Máy {machine_id} không nằm trong danh sách lớp của ca này."))?
            .clone();
        if kind == 1
            && matches!(
                student.practical_status.as_str(),
                "submitted" | "collected" | "deleted"
            )
        {
            let key = (
                session_id.to_string(),
                machine_id.to_string(),
                transfer_id.to_string(),
            );
            if let Some(files) = inner.practical_transfers.remove(&key) {
                for assembly in files.values() {
                    let _ = std::fs::remove_file(&assembly.path);
                }
            }
            return Ok(PracticalRecordOutcome {
                accepted: false,
                message: "Bỏ qua tự sao lưu đến muộn sau khi bài thực hành đã thu.".into(),
                warning: String::new(),
                complete: false,
                delete_manifest: None,
                unlock_machine: false,
                session_finished: false,
            });
        }
        let key = (
            session_id.to_string(),
            machine_id.to_string(),
            transfer_id.to_string(),
        );
        let assemblies = inner.practical_transfers.remove(&key).unwrap_or_default();
        // Kiểm chứng từng file ngay trên đĩa tạm theo luồng; chỉ nạp
        // vào RAM file được tiêu chí tự động tham chiếu và đủ nhỏ.
        let mut received: Vec<(String, u64, String, PathBuf)> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for (relative_path, size, sha) in &manifest {
            match assemblies.get(relative_path) {
                Some(assembly)
                    if assembly.total_size == *size
                        && &assembly.sha256_hex == sha
                        && ranges_complete(&assembly.ranges, *size)
                        && hash_file(&assembly.path)
                            .map(|(len, digest)| len == *size && &digest == sha)
                            .unwrap_or(false) =>
                {
                    received.push((
                        relative_path.clone(),
                        *size,
                        sha.clone(),
                        assembly.path.clone(),
                    ));
                }
                _ => problems.push(format!(
                    "chưa nhận đủ/không khớp SHA-256 file {relative_path}"
                )),
            }
        }
        // Cảnh báo ứng dụng đang mở/file khóa tách khỏi lỗi: hiện cho
        // giáo viên cả khi lượt thu trọn, không vào `problems` nên
        // không làm `complete=false` hay `accepted=false`.
        let (agent_detail, warning) = split_agent_warning(agent_message);
        // Mọi file trong manifest đã nhận đủ đoạn và khớp SHA-256
        // trên đĩa tạm hay chưa (trước khi cộng lỗi phía máy học sinh
        // như thiếu file bắt buộc/file đang bị khóa).
        let manifest_verified = received.len() == manifest.len();
        if !agent_complete && !agent_detail.is_empty() {
            problems.push(agent_detail);
        }

        // Đánh giá từ chính các file tạm đã kiểm chứng, TRƯỚC khi đưa
        // bất cứ file nào vào vị trí chính: lượt thu chưa trọn không
        // được ghi đè bản cũ đã lưu trên máy giáo viên.
        let check_paths: std::collections::HashSet<String> = session
            .practical
            .checks
            .iter()
            .map(|check| check.relative_path.to_ascii_lowercase())
            .collect();
        let mut evaluation_files: Vec<PracticalFileData> = Vec::new();
        let mut too_large_for_auto: Vec<String> = Vec::new();
        for (relative_path, size, _sha, source_path) in &received {
            if !check_paths.contains(&relative_path.to_ascii_lowercase()) {
                continue;
            }
            if *size > 32 * 1024 * 1024 {
                too_large_for_auto.push(relative_path.clone());
                continue;
            }
            if let Ok(data) = std::fs::read(source_path) {
                evaluation_files.push(PracticalFileData {
                    relative_path: relative_path.clone(),
                    data,
                });
            }
        }
        let mut evaluation = evaluate_practical(&session.practical, &evaluation_files);
        // Đủ file bắt buộc kết luận từ manifest đã kiểm chứng, không phụ
        // thuộc việc có nạp file lớn vào RAM để chấm tự động hay không.
        evaluation.present_files.clear();
        evaluation.missing_files.clear();
        for required in &session.practical.required_files {
            if received.iter().any(|(relative_path, size, _sha, _path)| {
                relative_path.eq_ignore_ascii_case(&required.relative_path)
                    && *size >= required.min_bytes.max(1)
            }) {
                evaluation
                    .present_files
                    .push(required.relative_path.clone());
            } else {
                evaluation
                    .missing_files
                    .push(required.relative_path.clone());
            }
        }
        evaluation.complete = evaluation.missing_files.is_empty();
        mark_too_large_checks_inconclusive(
            &mut evaluation,
            &session.practical,
            &too_large_for_auto,
        );
        let received_count = received.len();
        let mut complete = agent_complete && problems.is_empty() && evaluation.complete;
        // Chỉ đưa file vào vị trí chính khi lượt này đủ điều kiện:
        // - nộp/thu (kind 2/3): chỉ khi trọn vẹn (đủ file bắt buộc,
        //   máy học sinh báo trọn, mọi file khớp SHA-256). Chưa trọn
        //   thì giữ nguyên bản cũ trên đĩa, file tạm bị dọn ở dưới.
        // - tự sao lưu (kind 1): khi mọi file trong manifest đã nhận
        //   và kiểm chứng đủ, dù còn thiếu file bắt buộc (đó là bản
        //   sao lưu bài đang làm dở); manifest hỏng/thiếu đoạn thì
        //   không ghi đè bất cứ file cũ nào bằng phần nhận dở.
        let commit = if kind == 1 {
            manifest_verified
        } else {
            complete
        };
        let student_dir = Path::new("exam_practical")
            .join(safe_path_component(&session.id))
            .join(safe_path_component(&student.student_id));
        let mut stored: Vec<PracticalStoredFile> = Vec::new();
        if commit {
            // Chuẩn bị trọn vẹn trước khi đổi tên bất cứ file nào:
            // tạo thư mục đích và fsync từng file tạm đã kiểm chứng.
            // Lỗi ở bước này hủy cả lượt ghi, bản cũ còn nguyên.
            let mut staged: Vec<(PracticalStoredFile, PathBuf, PathBuf)> = Vec::new();
            let mut prepare_problems: Vec<String> = Vec::new();
            for (relative_path, size, sha, source_path) in &received {
                let saved_relative = student_dir.join(relative_path);
                let saved_path = data_dir.join(&saved_relative);
                let prepared = (|| -> Result<(), String> {
                    if let Some(parent) = saved_path.parent() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("không tạo được thư mục lưu bài: {e}"))?;
                    }
                    let staged_file = std::fs::OpenOptions::new()
                        .write(true)
                        .open(source_path)
                        .map_err(|e| format!("không mở được file thu tạm: {e}"))?;
                    staged_file
                        .sync_all()
                        .map_err(|e| format!("không đồng bộ được file thực hành: {e}"))
                })();
                match prepared {
                    Ok(()) => staged.push((
                        PracticalStoredFile {
                            relative_path: relative_path.clone(),
                            size: *size,
                            sha256_hex: sha.clone(),
                            saved_relative: saved_relative.to_string_lossy().replace('\\', "/"),
                        },
                        source_path.clone(),
                        saved_path,
                    )),
                    Err(e) => prepare_problems.push(format!("không lưu được {relative_path}: {e}")),
                }
            }
            if prepare_problems.is_empty() {
                // Đổi tên nguyên tử từng file tạm (cùng ổ đĩa trong
                // server_data) vào vị trí chính. Đổi tên lỗi giữa
                // chừng: lượt thành chưa trọn, không xóa bản học sinh;
                // `stored` chỉ gồm file đã thật sự vào vị trí để hợp
                // nhất siêu dữ liệu khớp với đĩa.
                for (file, source_path, saved_path) in staged {
                    match std::fs::rename(&source_path, &saved_path) {
                        Ok(()) => stored.push(file),
                        Err(e) => {
                            complete = false;
                            problems.push(format!(
                                "không hoàn tất lưu file thực hành {}: {e}",
                                file.relative_path
                            ));
                        }
                    }
                }
            } else {
                complete = false;
                problems.extend(prepare_problems);
            }
        }
        // Dọn file tạm còn lại của lượt này (lượt chưa trọn: toàn bộ
        // file tạm bị dọn, bản cũ trên đĩa không bị chạm tới).
        for assembly in assemblies.values() {
            let _ = std::fs::remove_file(&assembly.path);
            if let Some(parent) = assembly.path.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
        let mut next = session.clone();
        let target = next
            .student_mut(machine_id)
            .expect("đã kiểm tra máy thuộc danh sách lớp");
        // Chỉ thay toàn bộ danh sách file khi lượt trọn vẹn. Lượt
        // chưa trọn mà `stored` rỗng (thu/nộp chưa trọn, hoặc manifest
        // tự sao lưu hỏng) giữ nguyên cả file cũ trên đĩa lẫn siêu dữ
        // liệu; `stored` chỉ có nội dung khi tự sao lưu đã kiểm chứng
        // đủ manifest hoặc đổi tên lỗi giữa chừng, khi đó hợp nhất
        // theo từng file cho khớp đĩa.
        if complete {
            if !stored.is_empty() || manifest.is_empty() {
                target.practical_files = stored;
                target.practical_evaluation = Some(evaluation.clone());
            }
        } else {
            // Lượt chưa trọn không giữ evaluation cũ để tránh chấp nhận
            // điểm tự động của bản sao lưu trước.
            target.practical_evaluation = None;
            if !stored.is_empty() {
                for file in stored {
                    if let Some(existing) = target
                        .practical_files
                        .iter_mut()
                        .find(|f| f.relative_path.eq_ignore_ascii_case(&file.relative_path))
                    {
                        *existing = file;
                    } else {
                        target.practical_files.push(file);
                    }
                }
            }
        }
        target.practical_last_unix = Some(now_unix());
        target.last_seen_unix = Some(now_unix());
        let (status, message, delete_manifest) = if kind == 1 {
            (
                if problems.is_empty() {
                    "autosaved"
                } else {
                    "error"
                },
                if problems.is_empty() {
                    format!(
                        "Đã tự sao lưu {} file thực hành về máy giáo viên{}",
                        received_count,
                        if evaluation.complete {
                            ", đủ file bắt buộc"
                        } else {
                            ", còn thiếu file bắt buộc"
                        }
                    )
                } else {
                    format!("Tự sao lưu thực hành chưa trọn: {}", problems.join("; "))
                },
                None,
            )
        } else if complete {
            let manifest_text = manifest
                .iter()
                .map(|(path, size, sha)| format!("{path}\t{size}\t{sha}"))
                .collect::<Vec<_>>()
                .join("\n");
            (
                if kind == 2 { "submitted" } else { "collected" },
                format!(
                    "Máy giáo viên đã lưu và kiểm chứng đủ {} file thực hành; đang xóa bản trên máy học sinh theo quy chế hai pha",
                    received_count
                ),
                Some(manifest_text),
            )
        } else {
            let mut reasons = problems.clone();
            if !evaluation.missing_files.is_empty() {
                reasons.push(format!(
                    "thiếu file bắt buộc: {}",
                    evaluation.missing_files.join(", ")
                ));
            }
            (
                "incomplete",
                format!(
                    "Chưa đủ bài thực hành nên KHÔNG xóa bản trên máy học sinh: {}",
                    reasons.join("; ")
                ),
                None,
            )
        };
        target.practical_status = status.to_string();
        target.practical_message = message.clone();
        target.practical_warning = warning.clone();
        target.practical_collect_requested = kind != 1 && !complete;
        // Thông điệp outcome/nhật ký gồm cả cảnh báo để giáo viên thấy
        // ngay cả khi lượt thu trọn; trường `warning` riêng và
        // `practical_warning` giữ bản tách khỏi lỗi/trạng thái.
        let message = if warning.is_empty() {
            message
        } else {
            format!("{message} {warning}")
        };
        target
            .events
            .push((now_unix(), "practical".to_string(), message.clone()));
        let unlock_machine = kind != 1
            && complete
            && next.state == SessionState::Closing
            && next
                .student(machine_id)
                .map(|student| student_fully_collected(&next, student))
                .unwrap_or(false);
        let session_finished = maybe_finish_closing(&mut next);
        persist_session(&data_dir, Some(&next))?;
        inner.session = Some(next);
        Ok(PracticalRecordOutcome {
            accepted: problems.is_empty(),
            message,
            warning,
            complete,
            delete_manifest,
            unlock_machine,
            session_finished,
        })
    }

    pub fn mark_practical_deleted(&self, machine_id: &str, ok: bool, message: &str) -> bool {
        let mut finished = false;
        let _ = self.mutate_session(|session| {
            if let Some(student) = session.student_mut(machine_id) {
                // Ack xóa lỗi không được hạ trạng thái bài đã thu/kiểm
                // chứng đủ xuống incomplete (sẽ khóa máy vô hạn và mất
                // điều kiện kết thúc ca); chỉ ghi nhận bản học sinh
                // chưa xóa được. Ack ok mà chưa kiểm chứng đủ cũng
                // không được nâng thành collected.
                student.practical_status = if ok && practical_verified(student) {
                    "deleted".to_string()
                } else if practical_verified(student) {
                    student.practical_status.clone()
                } else {
                    "incomplete".to_string()
                };
                student.practical_message = message.to_string();
                student.practical_last_unix = Some(now_unix());
                student.events.push((
                    now_unix(),
                    "practical-delete".to_string(),
                    message.to_string(),
                ));
            }
            finished = maybe_finish_closing(session);
            Ok(())
        });
        finished
    }

    pub fn practical_queue_json(&self) -> String {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"enabled\":false,\"items\":[]}".to_string();
        };
        if !session.practical.enabled {
            return "{\"ok\":true,\"enabled\":false,\"items\":[]}".to_string();
        }
        let mut items = Vec::new();
        for student in &session.roster {
            let criteria: Vec<String> = session
                .practical
                .criteria
                .iter()
                .map(|criterion| {
                    let auto = student
                        .practical_evaluation
                        .as_ref()
                        .and_then(|e| {
                            e.auto_by_criterion
                                .iter()
                                .find(|(id, _)| id == &criterion.id)
                                .map(|(_, p)| *p)
                        })
                        .unwrap_or(0);
                    let scored = student.practical_score(&criterion.id);
                    format!(
                        "{{\"id\":{},\"label\":{},\"max_milli\":{},\"auto_milli\":{},\"points_milli\":{},\"comment\":{}}}",
                        jstr(&criterion.id),
                        jstr(&criterion.label),
                        criterion.max_milli,
                        auto,
                        scored.map(|(p, _)| p.to_string()).unwrap_or_else(|| "null".into()),
                        jstr(scored.map(|(_, c)| c).unwrap_or(""))
                    )
                })
                .collect();
            let checks: Vec<String> = student
                .practical_evaluation
                .as_ref()
                .map(|evaluation| {
                    evaluation
                        .results
                        .iter()
                        .map(|result| {
                            format!(
                                "{{\"id\":{},\"criterion_id\":{},\"label\":{},\"passed\":{},\"status\":{},\"status_label\":{},\"detail\":{},\"points_milli\":{},\"max_milli\":{}}}",
                                jstr(&result.check_id),
                                jstr(&result.criterion_id),
                                jstr(&result.label),
                                result.passed,
                                jstr(result.status.as_str()),
                                jstr(result.status.label_vi()),
                                jstr(&result.detail),
                                result.points_milli,
                                result.max_milli
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let files: Vec<String> = student
                .practical_files
                .iter()
                .map(|file| {
                    format!(
                        "{{\"relative_path\":{},\"size\":{},\"sha256\":{},\"saved_relative\":{}}}",
                        jstr(&file.relative_path),
                        file.size,
                        jstr(&file.sha256_hex),
                        jstr(&file.saved_relative)
                    )
                })
                .collect();
            let g = grade_student(session, student);
            items.push(format!(
                "{{\"machine_id\":{},\"student_id\":{},\"name\":{},\"status\":{},\"message\":{},\"warning\":{},\"complete\":{},\"inconclusive_checks\":{},\"missing\":[{}],\"files\":[{}],\"checks\":[{}],\"criteria\":[{}],\"auto_milli\":{},\"manual_milli\":{},\"final_milli\":{},\"pending\":{}}}",
                jstr(&student.machine_id),
                jstr(&student.student_id),
                jstr(&student.name),
                jstr(&student.practical_status),
                jstr(&student.practical_message),
                jstr(&student.practical_warning),
                student.practical_evaluation.as_ref().map(|e| e.complete).unwrap_or(false),
                student
                    .practical_evaluation
                    .as_ref()
                    .map(|e| e.inconclusive_checks)
                    .unwrap_or(0),
                student
                    .practical_evaluation
                    .as_ref()
                    .map(|e| e.missing_files.iter().map(|f| jstr(f)).collect::<Vec<_>>().join(","))
                    .unwrap_or_default(),
                files.join(","),
                checks.join(","),
                criteria.join(","),
                g.practical_auto_milli,
                jopt_i64(g.practical_manual_milli),
                g.practical_final_milli,
                g.practical_pending > 0
            ));
        }
        format!(
            "{{\"ok\":true,\"enabled\":true,\"folder\":{},\"items\":[{}]}}",
            jstr(&session.practical_folder),
            items.join(",")
        )
    }

    pub fn set_practical_score(
        &self,
        machine_id: &str,
        criterion_id: &str,
        points_milli: i64,
        comment: &str,
    ) -> Result<(), String> {
        self.mutate_session(|session| {
            if !session.practical.enabled {
                return Err("Ca này không có phần thực hành.".into());
            }
            let criterion = session
                .practical
                .criteria
                .iter()
                .find(|c| c.id == criterion_id)
                .ok_or_else(|| "Không tìm thấy tiêu chí thực hành này.".to_string())?;
            if points_milli < 0 || points_milli > criterion.max_milli {
                return Err(format!(
                    "Điểm tiêu chí '{}' phải từ 0 đến {} điểm.",
                    criterion.label,
                    milli_json(criterion.max_milli)
                ));
            }
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            match student
                .practical_scores
                .iter_mut()
                .find(|(id, _, _)| id == criterion_id)
            {
                Some(slot) => {
                    slot.1 = points_milli;
                    slot.2 = comment.to_string();
                }
                None => student.practical_scores.push((
                    criterion_id.to_string(),
                    points_milli,
                    comment.to_string(),
                )),
            }
            Ok(())
        })
    }

    /// Chấp nhận điểm tự động gợi ý cho mọi tiêu chí chưa chấm của một
    /// học sinh; giáo viên vẫn sửa từng tiêu chí sau đó được.
    pub fn accept_practical_auto(&self, machine_id: &str) -> Result<(), String> {
        // Kiểm chứng lại file đã lưu trên đĩa trước khi chấp nhận điểm:
        // bản tự sao lưu thiếu file hoặc file đã hỏng không được tính.
        {
            let inner = self.lock();
            let session = inner
                .session
                .as_ref()
                .ok_or_else(|| "Hiện không có ca kiểm tra nào.".to_string())?;
            if !session.practical.enabled {
                return Err("Ca này không có phần thực hành.".into());
            }
            let student = session.student(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            if student
                .practical_evaluation
                .as_ref()
                .map(|e| e.inconclusive_checks)
                .unwrap_or(0)
                > 0
            {
                return Err(
                    "Chưa chấp nhận điểm tự động vì có kiểm tra không kết luận được (điểm tự động đang là 0 do chưa kiểm chứng, không phải học sinh chưa đạt). Thầy mở file chấm tay từng tiêu chí."
                        .into(),
                );
            }
            if !practical_verified(student) {
                let missing = student
                    .practical_evaluation
                    .as_ref()
                    .map(|e| e.missing_files.join(", "))
                    .unwrap_or_default();
                return Err(format!(
                    "Chưa chấp nhận điểm tự động vì bài thực hành chưa thu/kiểm chứng đủ (trạng thái: {}{}). Thầy thu lại đủ file rồi chấm.",
                    student.practical_status,
                    if missing.is_empty() {
                        String::new()
                    } else {
                        format!("; còn thiếu {missing}")
                    }
                ));
            }
            for required in &session.practical.required_files {
                let Some(file) = student.practical_files.iter().find(|file| {
                    file.relative_path
                        .eq_ignore_ascii_case(&required.relative_path)
                        && file.size >= required.min_bytes.max(1)
                }) else {
                    return Err(format!(
                        "Chưa chấp nhận điểm tự động vì thiếu file bắt buộc {}.",
                        required.relative_path
                    ));
                };
                let (len, digest) = hash_file(&inner.data_dir.join(&file.saved_relative))
                    .map_err(|e| format!("Chưa chấp nhận điểm tự động: {e}"))?;
                if len != file.size || digest != file.sha256_hex {
                    return Err(format!(
                        "Chưa chấp nhận điểm tự động vì file {} đã lưu không còn khớp kiểm chứng.",
                        required.relative_path
                    ));
                }
            }
        }
        self.mutate_session(|session| {
            if !session.practical.enabled {
                return Err("Ca này không có phần thực hành.".into());
            }
            let criteria = session.practical.criteria.clone();
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            if !practical_verified(student) {
                return Err(
                    "Bài thực hành vừa thay đổi trạng thái, chưa thu/kiểm chứng đủ nên chưa chấp nhận điểm tự động."
                        .into(),
                );
            }
            let evaluation = student.practical_evaluation.clone().ok_or_else(|| {
                "Học sinh chưa có bản thực hành đã thu để chấm tự động.".to_string()
            })?;
            for criterion in criteria {
                if student.practical_score(&criterion.id).is_none() {
                    let auto = evaluation
                        .auto_by_criterion
                        .iter()
                        .find(|(id, _)| id == &criterion.id)
                        .map(|(_, p)| *p)
                        .unwrap_or(0);
                    student.practical_scores.push((
                        criterion.id,
                        auto,
                        "Giáo viên chấp nhận điểm kiểm tra tự động".to_string(),
                    ));
                }
            }
            Ok(())
        })
    }

    // ---------- Chấm tự luận ----------

    /// Hàng đợi chấm tự luận: `{"ok":true,"items":[{machine_id,student_id,
    /// name,qid,question_text,max_milli,answer_text,points_milli,comment,
    /// submitted}]}`. Gồm mọi câu tự luận của học sinh đã nộp (kể cả bỏ
    /// trống) và câu đã có bài viết của học sinh chưa nộp; câu chưa chấm
    /// có `points_milli: null`. Chưa chấm xếp trước.
    pub fn essay_queue_json(&self) -> String {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"items\":[]}".to_string();
        };
        let mut ungraded = Vec::new();
        let mut graded = Vec::new();
        for student in &session.roster {
            for question in session
                .exam
                .questions
                .iter()
                .filter(|q| matches!(q.kind, Kind::Essay))
            {
                let answer_text = student
                    .answers
                    .iter()
                    .find(|a| a.qid == question.id)
                    .map(|a| a.text.clone())
                    .unwrap_or_default();
                if !student.submitted && answer_text.trim().is_empty() {
                    continue;
                }
                let scored = student.essay_score(&question.id);
                let question_index = session
                    .exam
                    .questions
                    .iter()
                    .position(|q| q.id == question.id)
                    .map(|i| i + 1)
                    .unwrap_or(0);
                let guide = question.correct.first().map(|g| g.as_str()).unwrap_or("");
                let row = format!(
                    "{{\"machine_id\":{},\"student_id\":{},\"name\":{},\"qid\":{},\
                     \"question_index\":{},\"question_text\":{},\"guide\":{},\
                     \"max_milli\":{},\"answer_text\":{},\
                     \"points_milli\":{},\"comment\":{},\"submitted\":{}}}",
                    jstr(&student.machine_id),
                    jstr(&student.student_id),
                    jstr(&student.name),
                    jstr(&question.id),
                    question_index,
                    jstr(&question.text),
                    jstr(guide),
                    question.points_milli,
                    jstr(&answer_text),
                    scored
                        .map(|(p, _)| p.to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    jstr(scored.map(|(_, c)| c).unwrap_or("")),
                    student.submitted
                );
                if scored.is_some() {
                    graded.push(row);
                } else {
                    ungraded.push(row);
                }
            }
        }
        ungraded.extend(graded);
        format!("{{\"ok\":true,\"items\":[{}]}}", ungraded.join(","))
    }

    /// Chấm một câu tự luận. Điểm không vượt điểm tối đa của câu.
    pub fn set_essay_score(
        &self,
        machine_id: &str,
        qid: &str,
        points_milli: i64,
        comment: &str,
    ) -> Result<(), String> {
        self.mutate_session(|session| {
            let question = session
                .exam
                .questions
                .iter()
                .find(|q| q.id == qid)
                .ok_or_else(|| "Không tìm thấy câu hỏi này trong đề.".to_string())?;
            if !matches!(question.kind, Kind::Essay) {
                return Err("Câu này chấm tự động, không chấm tay được.".to_string());
            }
            if points_milli < 0 || points_milli > question.points_milli {
                return Err(format!(
                    "Điểm chấm vượt điểm tối đa của câu ({} điểm).",
                    milli_json(question.points_milli)
                ));
            }
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            match student.essay_scores.iter_mut().find(|(q, _, _)| q == qid) {
                Some(slot) => {
                    slot.1 = points_milli;
                    slot.2 = comment.to_string();
                }
                None => {
                    student
                        .essay_scores
                        .push((qid.to_string(), points_milli, comment.to_string()))
                }
            }
            Ok(())
        })
    }

    // ---------- Xuất điểm ----------

    /// Bảng điểm CSV (UTF-8 BOM, dấu phẩy, điểm thang 10 hai chữ số thập
    /// phân). Chưa có ca thì chỉ có dòng tiêu đề.
    pub fn export_csv(&self) -> String {
        let rows = self.export_rows();
        Self::export_csv_rows(&rows)
    }
    fn export_csv_for(session: &Session) -> String {
        Self::export_csv_rows(&Self::export_rows_for(session))
    }
    fn export_csv_rows(rows: &[ExportRow]) -> String {
        let mut out = String::from("\u{feff}");
        out.push_str(&EXPORT_HEADER.join(","));
        out.push_str("\r\n");
        for row in rows {
            let cells: Vec<String> = row.cells().iter().map(|c| csv_cell(c)).collect();
            out.push_str(&cells.join(","));
            out.push_str("\r\n");
        }
        out
    }

    /// Bảng điểm XLSX (zip stored, sheet inlineStr, cột điểm thang 10 là
    /// số). Chưa có ca thì file chỉ có dòng tiêu đề.
    pub fn export_xlsx(&self) -> Vec<u8> {
        build_xlsx(&self.export_rows())
    }
    fn export_xlsx_for(session: &Session) -> Vec<u8> {
        build_xlsx(&Self::export_rows_for(session))
    }

    fn export_rows(&self) -> Vec<ExportRow> {
        let session = {
            let mut inner = self.lock();
            expire_locked(&mut inner);
            inner.session.clone()
        };
        match &session {
            Some(session) => Self::export_rows_for(session),
            None => Vec::new(),
        }
    }
    fn export_rows_for(session: &Session) -> Vec<ExportRow> {
        session
            .roster
            .iter()
            .enumerate()
            .map(|(idx, student)| {
                let g = grade_student(session, student);
                let absent = student.attendance_status == "absent"
                    || (student.attendance_status == "present"
                        && student.seq == 0
                        && student.last_seen_unix.is_none()
                        && session.state == SessionState::Finished);
                let status = if student.attendance_status == "exempt" {
                    "Miễn thi"
                } else if absent {
                    "Vắng"
                } else if student.submitted {
                    "Đã nộp"
                } else {
                    "Chưa nộp"
                };
                let mut note = String::new();
                if !g.pending_qids.is_empty() {
                    note = format!("Chờ chấm {} câu tự luận", g.pending_qids.len());
                }
                if session.practical.enabled {
                    if !note.is_empty() {
                        note.push_str("; ");
                    }
                    note.push_str(&format!("Thực hành: {}", student.practical_status));
                    if let Some(evaluation) = &student.practical_evaluation {
                        if !evaluation.missing_files.is_empty() {
                            note.push_str(&format!(
                                ", thiếu {}",
                                evaluation.missing_files.join(", ")
                            ));
                        }
                    }
                    if g.practical_pending > 0 {
                        note.push_str(", chờ giáo viên chấm tiêu chí (tổng tạm tính)");
                    }
                }
                ExportRow {
                    index: idx + 1,
                    student_id: student.student_id.clone(),
                    name: student.name.clone(),
                    class_name: session.class_name.clone(),
                    machine_id: student.machine_id.clone(),
                    status: status.to_string(),
                    answered: student.answered_count(),
                    total_questions: session.exam.questions.len(),
                    auto_milli: g.auto_milli,
                    essay_milli: g.essay_milli,
                    theory_scaled_milli: g.theory_scaled_milli,
                    practical_auto_milli: g.practical_auto_milli,
                    practical_manual_milli: g.practical_manual_milli,
                    practical_final_milli: g.practical_final_milli,
                    practical_status: if session.practical.enabled {
                        student.practical_status.clone()
                    } else {
                        String::new()
                    },
                    total_milli: g.total_milli,
                    // Vắng: để trống điểm thay vì 0 để không lẫn với bài 0 điểm.
                    score10: if absent || student.attendance_status == "exempt" {
                        None
                    } else {
                        Some(score10(g.total_milli, g.max_milli))
                    },
                    note,
                    violations: format!(
                        "{}/{}",
                        student
                            .violations
                            .iter()
                            .filter(|v| v.status == "new")
                            .count(),
                        student.violations.len()
                    ),
                }
            })
            .collect()
    }
}

const EXPORT_HEADER: [&str; 18] = [
    "STT",
    "Mã học sinh",
    "Họ tên",
    "Lớp",
    "Máy",
    "Trạng thái",
    "Đã trả lời",
    "Điểm tự động",
    "Điểm tự luận",
    "Điểm lý thuyết quy đổi",
    "Điểm thực hành tự động gợi ý",
    "Điểm thực hành giáo viên chấm",
    "Điểm thực hành tính vào tổng",
    "Trạng thái thực hành",
    "Điểm tổng",
    "Điểm thang 10",
    "Ghi chú",
    "Vi phạm chưa xử lí / tổng",
];

struct ExportRow {
    index: usize,
    student_id: String,
    name: String,
    class_name: String,
    machine_id: String,
    status: String,
    answered: usize,
    total_questions: usize,
    auto_milli: i64,
    essay_milli: i64,
    theory_scaled_milli: i64,
    practical_auto_milli: i64,
    practical_manual_milli: Option<i64>,
    practical_final_milli: i64,
    practical_status: String,
    total_milli: i64,
    score10: Option<f64>,
    note: String,
    violations: String,
}

impl ExportRow {
    fn cells(&self) -> Vec<String> {
        vec![
            self.index.to_string(),
            self.student_id.clone(),
            self.name.clone(),
            self.class_name.clone(),
            self.machine_id.clone(),
            self.status.clone(),
            format!("{}/{}", self.answered, self.total_questions),
            milli_json(self.auto_milli),
            milli_json(self.essay_milli),
            milli_json(self.theory_scaled_milli),
            milli_json(self.practical_auto_milli),
            self.practical_manual_milli
                .map(milli_json)
                .unwrap_or_default(),
            milli_json(self.practical_final_milli),
            self.practical_status.clone(),
            milli_json(self.total_milli),
            self.score10.map(|s| format!("{s:.2}")).unwrap_or_default(),
            self.note.clone(),
            self.violations.clone(),
        ]
    }
}

fn csv_cell(s: &str) -> String {
    // Chống công thức độc trong CSV: ô bắt đầu = + - @ (kể cả sau
    // khoảng trắng/tab) bị Excel chạy như công thức.
    let trimmed = s.trim_start_matches([' ', '\t']);
    let s_owned;
    let s = if trimmed.starts_with(['=', '+', '-', '@']) {
        s_owned = format!("'{s}");
        &s_owned
    } else {
        s
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

// ---------- Lưu/khôi phục ca thi ----------

fn expire_locked(inner: &mut Inner) -> bool {
    let expired = matches!(
        &inner.session,
        Some(s) if s.state == SessionState::Running && now_unix() >= s.ends_unix
    );
    if !expired {
        return false;
    }
    if let Some(session) = &mut inner.session {
        session.state = SessionState::Expired;
        // Lệnh thu bài phải được phát dù nơi kích hoạt hết giờ này
        // không phát lệnh: cờ chờ phát bền vững cho luồng nền.
        session.expire_broadcast_pending = true;
        for student in &mut session.roster {
            if student.is_absent_or_exempt() {
                continue;
            }
            if !student.submitted {
                student.collect_requested = true;
            }
            if session.practical.enabled && !practical_verified(student) {
                student.practical_collect_requested = true;
            }
        }
        // Lưu trạng thái mới; lỗi đĩa không chặn việc hết giờ trong bộ nhớ
        // (khởi động lại sẽ tự suy ra hết giờ từ ends_unix).
        let _ = persist_session(&inner.data_dir, Some(session));
    }
    upsert_usage_locked(inner);
    true
}

/// Định dạng file ca thi: dòng đầu là dấu hiệu phiên bản, mỗi dòng sau là
/// các trường tách bằng tab đã escape (xem [`esc`]). Bản chụp đề và bài làm
/// dùng chính serialize/encode của common rồi escape thành một trường.
///
/// Đây là lần ghi đầy đủ ("nén" nhật ký tự lưu): chỉ dùng khi trạng
/// thái ca thay đổi ngoài gói tự lưu (phát ca, tạm dừng, chấm, thu
/// thực hành...) hoặc nhật ký đã quá dài. Bản chụp ghi kèm mốc nhật
/// ký đã bao gồm; ghi xong mới xóa nhật ký, mất điện giữa hai bước
/// thì bản ghi cũ hơn mốc tự bị bỏ qua khi phát lại.
fn archived_session_path(data_dir: &Path, session_id: &str) -> PathBuf {
    let safe: String = session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    data_dir.join(SESSIONS_DIR).join(format!("{safe}.session"))
}
fn persist_archived_session(data_dir: &Path, session: &Session) -> Result<(), String> {
    atomic_write(
        &archived_session_path(data_dir, &session.id),
        serialize_session(session).as_bytes(),
    )
}
fn load_archived_sessions(data_dir: &Path, exams: &[Exam]) -> Vec<Session> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(data_dir.join(SESSIONS_DIR))
        .map(|e| {
            e.flatten()
                .map(|x| x.path())
                .filter(|p| p.extension().map(|x| x == "session").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        if let Some(session) = load_session(&path, exams) {
            if !out.iter().any(|x: &Session| x.id == session.id) {
                out.push(session);
            }
        }
    }
    out.sort_by_key(|x| x.started_unix);
    out
}
fn persist_session(data_dir: &Path, session: Option<&Session>) -> Result<(), String> {
    let path = data_dir.join(SESSION_FILE);
    let Some(session) = session else {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Không xóa được file ca thi: {e}")),
        }
        return clear_session_journal(data_dir);
    };
    let out = serialize_session(session);
    atomic_write(&path, out.as_bytes())?;
    // Bản riêng của ca để dạy nối tiết không ghi đè ca trước.
    atomic_write(
        &archived_session_path(data_dir, &session.id),
        out.as_bytes(),
    )?;
    if let Err(e) = clear_session_journal(data_dir) {
        eprintln!("[exam] {e} (bản chụp đầy đủ đã lưu, nhật ký cũ sẽ bị bỏ qua theo mốc).");
    }
    Ok(())
}
fn serialize_session(session: &Session) -> String {
    let mut out = String::from("QLPM_EXAM_SESSION_V1\n");
    out.push_str(&format!(
        "session\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        esc(&session.id),
        esc(&session.exam.id),
        esc(&session.class_name),
        session.duration_mins,
        session.started_unix,
        session.ends_unix,
        session.show_score as u8,
        session.lock_internet as u8,
        session.state.as_str(),
        session.paused_remaining_secs,
        session.journal_watermark,
        // Hai cột cuối thêm sau: phòng của ca + cờ chờ phát lệnh thu
        // bài hết giờ. File ca cũ thiếu hai cột này vẫn đọc được
        // (phòng rỗng = phòng hiện tại khi khôi phục, cờ suy từ trạng
        // thái hết giờ/chờ thu).
        esc(&session.room_name),
        session.expire_broadcast_pending as u8,
        // Hai cột cuối thêm ở v1.9.0: phòng chờ kiểu B đang mở +
        // thời điểm mở. File ca cũ thiếu hai cột này vẫn đọc được
        // (phòng chờ đóng).
        session.lobby_open as u8,
        session.lobby_opened_unix
    ));
    out.push_str(&format!(
        "exam_snapshot\t{}\n",
        esc(&serialize_exam(&session.exam))
    ));
    out.push_str(&format!(
        "practical_config\t{}\t{}\n",
        esc(&serialize_practical_config(&session.practical)),
        esc(&session.practical_folder)
    ));
    for starter in &session.starter_data {
        out.push_str(&format!(
            "practical_starter\t{}\t{}\n",
            esc(&starter.relative_path),
            base64_encode(&starter.data)
        ));
    }
    for student in &session.roster {
        out.push_str(&format!(
            "student\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&student.student_id),
            esc(&student.name),
            esc(if student.machine_id.is_empty() {
                &student.student_id
            } else {
                &student.machine_id
            }),
            student.seed,
            student.seq,
            student.submitted as u8,
            student
                .submitted_unix
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".to_string()),
            student.focus,
            student
                .last_seen_unix
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".to_string()),
            student.collect_requested as u8,
            esc(&encode_answers(&student.answers))
        ));
        out.push_str(&format!(
            "attendance\t{}\t{}\n",
            esc(&student.student_id),
            esc(&student.attendance_status)
        ));
        // Danh tính phòng chờ khóa theo mã học sinh (không theo máy):
        // máy thật có thể rỗng khi chưa chọn, khác cột máy ở dòng
        // student vốn dùng mã học sinh làm chỗ giữ chỗ cho file cũ.
        out.push_str(&format!(
            "identity\t{}\t{}\t{}\t{}\t{}\n",
            esc(&student.student_id),
            esc(&student.machine_id),
            esc(&student.identity_source),
            student.identity_confirmed as u8,
            student
                .identity_unix
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".to_string())
        ));
        for (qid, points, comment) in &student.essay_scores {
            out.push_str(&format!(
                "essay\t{}\t{}\t{}\t{}\n",
                esc(if student.machine_id.is_empty() {
                    &student.student_id
                } else {
                    &student.machine_id
                }),
                esc(qid),
                points,
                esc(comment)
            ));
        }
        for v in &student.violations {
            out.push_str(&format!(
                "violation\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                esc(if student.machine_id.is_empty() {
                    &student.student_id
                } else {
                    &student.machine_id
                }),
                esc(&v.id),
                v.unix,
                v.kind_code,
                v.severity,
                esc(&v.detail),
                esc(&v.active_app),
                esc(&v.window_title),
                esc(&v.status),
                esc(&v.teacher_note),
                v.handled_unix
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".to_string())
            ));
        }
        out.push_str(&format!(
            "practical_state\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(if student.machine_id.is_empty() {
                &student.student_id
            } else {
                &student.machine_id
            }),
            esc(&student.practical_status),
            esc(&student.practical_message),
            student
                .practical_last_unix
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".to_string()),
            student.practical_collect_requested as u8,
            esc(&student.practical_warning)
        ));
        for file in &student.practical_files {
            out.push_str(&format!(
                "practical_file\t{}\t{}\t{}\t{}\t{}\n",
                esc(if student.machine_id.is_empty() {
                    &student.student_id
                } else {
                    &student.machine_id
                }),
                esc(&file.relative_path),
                file.size,
                esc(&file.sha256_hex),
                esc(&file.saved_relative)
            ));
        }
        for (criterion_id, points, comment) in &student.practical_scores {
            out.push_str(&format!(
                "practical_score\t{}\t{}\t{}\t{}\n",
                esc(if student.machine_id.is_empty() {
                    &student.student_id
                } else {
                    &student.machine_id
                }),
                esc(criterion_id),
                points,
                esc(comment)
            ));
        }
        for (unix, kind, detail) in &student.events {
            out.push_str(&format!(
                "event\t{}\t{}\t{}\t{}\n",
                esc(if student.machine_id.is_empty() {
                    &student.student_id
                } else {
                    &student.machine_id
                }),
                unix,
                esc(kind),
                esc(detail)
            ));
        }
    }
    for (unix, kind, detail) in &session.identity_log {
        out.push_str(&format!(
            "identity_log\t{}\t{}\t{}\n",
            unix,
            esc(kind),
            esc(detail)
        ));
    }
    if let Some((from, to, reason, unix, was_submitted)) = &session.pending_transfer {
        out.push_str(&format!(
            "pending_transfer\t{}\t{}\t{}\t{}\t{}\n",
            esc(from),
            esc(to),
            esc(reason),
            unix,
            *was_submitted as u8
        ));
    }
    for h in &session.key_history {
        let mut fields: Vec<String> = vec![
            "keychange".to_string(),
            h.unix.to_string(),
            esc(&h.qid),
            esc(&h.old_correct.join(",")),
            esc(&h.new_correct.join(",")),
            esc(&h.reason),
            h.scores.len().to_string(),
        ];
        for (sid, old, new) in &h.scores {
            fields.push(esc(sid));
            fields.push(old.to_string());
            fields.push(new.to_string());
        }
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}

fn load_session(path: &Path, exams: &[Exam]) -> Option<Session> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "QLPM_EXAM_SESSION_V1" {
        eprintln!(
            "[exam] File ca thi {} sai định dạng, bỏ qua.",
            path.display()
        );
        return None;
    }
    let mut header: Option<Vec<String>> = None;
    let mut snapshot: Option<Exam> = None;
    let mut roster: Vec<StudentState> = Vec::new();
    let mut essay_rows: Vec<(String, String, i64, String)> = Vec::new();
    let mut violation_rows: Vec<(String, Violation)> = Vec::new();
    let mut event_rows: Vec<(String, i64, String, String)> = Vec::new();
    let mut key_history: Vec<KeyChange> = Vec::new();
    let mut practical = PracticalConfig::default();
    let mut practical_folder = String::new();
    let mut starter_data: Vec<PracticalFileData> = Vec::new();
    let mut practical_state_rows: Vec<(String, String, String, Option<i64>, bool, String)> =
        Vec::new();
    let mut practical_file_rows: Vec<(String, PracticalStoredFile)> = Vec::new();
    let mut practical_score_rows: Vec<(String, String, i64, String)> = Vec::new();
    let mut pending_transfer: Option<(String, String, String, i64, bool)> = None;
    let mut attendance_rows: Vec<(String, String)> = Vec::new();
    let mut identity_rows: Vec<(String, String, String, bool, Option<i64>)> = Vec::new();
    let mut identity_log: Vec<(i64, String, String)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<String> = line.split('\t').map(unesc).collect();
        match fields.first().map(|s| s.as_str()) {
            Some("session") if fields.len() >= 10 => header = Some(fields),
            Some("exam_snapshot") if fields.len() >= 2 => {
                snapshot = deserialize_exam(&fields[1]).ok();
            }
            Some("student") if fields.len() >= 12 => {
                roster.push(StudentState {
                    student_id: fields[1].clone(),
                    name: fields[2].clone(),
                    machine_id: fields[3].clone(),
                    attendance_status: "present".to_string(),
                    identity_source: String::new(),
                    identity_confirmed: false,
                    identity_unix: None,
                    seed: fields[4].parse().unwrap_or(1),
                    seq: fields[5].parse().unwrap_or(0),
                    submitted: fields[6] == "1",
                    submitted_unix: fields[7].parse().ok(),
                    focus: fields[8].parse().unwrap_or(0),
                    last_seen_unix: fields[9].parse().ok(),
                    collect_requested: fields[10] == "1",
                    answers: decode_answers(&fields[11]).unwrap_or_default(),
                    essay_scores: Vec::new(),
                    violations: Vec::new(),
                    events: Vec::new(),
                    practical_status: "waiting".to_string(),
                    practical_files: Vec::new(),
                    practical_evaluation: None,
                    practical_scores: Vec::new(),
                    practical_last_unix: None,
                    practical_message: String::new(),
                    practical_warning: String::new(),
                    practical_collect_requested: false,
                });
            }
            Some("attendance") if fields.len() >= 3 => {
                attendance_rows.push((fields[1].clone(), fields[2].clone()))
            }
            Some("identity") if fields.len() >= 6 => {
                identity_rows.push((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].clone(),
                    fields[4] == "1",
                    fields[5].parse().ok(),
                ));
            }
            Some("identity_log") if fields.len() >= 4 => {
                identity_log.push((
                    fields[1].parse().unwrap_or(0),
                    fields[2].clone(),
                    fields[3].clone(),
                ));
            }
            Some("essay") if fields.len() >= 5 => {
                essay_rows.push((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].parse().unwrap_or(0),
                    fields[4].clone(),
                ));
            }
            Some("violation") if fields.len() >= 12 => {
                violation_rows.push((
                    fields[1].clone(),
                    Violation {
                        id: fields[2].clone(),
                        unix: fields[3].parse().unwrap_or(0),
                        kind_code: fields[4].parse().unwrap_or(9),
                        severity: fields[5].parse().unwrap_or(1),
                        detail: fields[6].clone(),
                        active_app: fields[7].clone(),
                        window_title: fields[8].clone(),
                        status: fields[9].clone(),
                        teacher_note: fields[10].clone(),
                        handled_unix: fields[11].parse().ok(),
                    },
                ));
            }
            Some("event") if fields.len() >= 5 => {
                event_rows.push((
                    fields[1].clone(),
                    fields[2].parse().unwrap_or(0),
                    fields[3].clone(),
                    fields[4].clone(),
                ));
            }
            Some("practical_config") if fields.len() >= 3 => {
                if let Ok(config) = deserialize_practical_config(&fields[1]) {
                    practical = config;
                }
                practical_folder = fields[2].clone();
            }
            Some("practical_starter") if fields.len() >= 3 => {
                if let Some(data) = base64_decode(&fields[2]) {
                    starter_data.push(PracticalFileData {
                        relative_path: fields[1].clone(),
                        data,
                    });
                }
            }
            Some("practical_state") if fields.len() >= 6 => {
                practical_state_rows.push((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].clone(),
                    fields[4].parse().ok(),
                    fields[5] == "1",
                    // File ca cũ chưa có cột cảnh báo: mặc định trống.
                    fields.get(6).cloned().unwrap_or_default(),
                ));
            }
            Some("practical_file") if fields.len() >= 6 => {
                practical_file_rows.push((
                    fields[1].clone(),
                    PracticalStoredFile {
                        relative_path: fields[2].clone(),
                        size: fields[3].parse().unwrap_or(0),
                        sha256_hex: fields[4].clone(),
                        saved_relative: fields[5].clone(),
                    },
                ));
            }
            Some("practical_score") if fields.len() >= 5 => {
                practical_score_rows.push((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].parse().unwrap_or(0),
                    fields[4].clone(),
                ));
            }
            Some("pending_transfer") if fields.len() >= 5 => {
                pending_transfer = Some((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].clone(),
                    fields[4].parse().unwrap_or(0),
                    fields.get(5).map(|v| v == "1").unwrap_or(false),
                ));
            }
            Some("keychange") if fields.len() >= 7 => {
                let count: usize = fields[6].parse().unwrap_or(0);
                let mut scores = Vec::new();
                for i in 0..count {
                    let at = 7 + i * 3;
                    if fields.len() >= at + 3 {
                        scores.push((
                            fields[at].clone(),
                            fields[at + 1].parse().unwrap_or(0),
                            fields[at + 2].parse().unwrap_or(0),
                        ));
                    }
                }
                let split_correct = |raw: &str| -> Vec<String> {
                    if raw.is_empty() {
                        Vec::new()
                    } else {
                        raw.split(',').map(|v| v.to_string()).collect()
                    }
                };
                key_history.push(KeyChange {
                    unix: fields[1].parse().unwrap_or(0),
                    qid: fields[2].clone(),
                    old_correct: split_correct(&fields[3]),
                    new_correct: split_correct(&fields[4]),
                    reason: fields[5].clone(),
                    scores,
                });
            }
            _ => {
                eprintln!("[exam] File ca thi có dòng không nhận diện được, bỏ qua dòng đó.");
            }
        }
    }
    for (student_id, status) in attendance_rows {
        if let Some(student) = roster.iter_mut().find(|s| s.student_id == student_id) {
            student.attendance_status = if matches!(status.as_str(), "absent" | "exempt") {
                status
            } else {
                "present".into()
            };
        }
    }
    if identity_rows.is_empty() {
        // File ca cũ: cột máy dùng mã học sinh làm chỗ giữ chỗ khi
        // chưa gán máy/vắng-miễn thi. Gỡ chỗ giữ chỗ đó để phòng chờ
        // không tưởng học sinh đã gắn máy trùng mã của mình; máy gán
        // thật khác mã học sinh giữ nguyên, coi như gán trước chưa
        // xác nhận (ca đang chạy cũ thì coi như đã chốt danh tính).
        let waiting_old = header
            .as_ref()
            .map(|h| h.get(9).map(|v| v == "waiting").unwrap_or(false))
            .unwrap_or(false);
        for student in &mut roster {
            if student.machine_id == student.student_id || student.is_absent_or_exempt() {
                student.machine_id = String::new();
            } else if !student.machine_id.trim().is_empty() {
                student.identity_source = if waiting_old {
                    "preassigned".to_string()
                } else {
                    "teacher".to_string()
                };
                student.identity_confirmed = !waiting_old;
            }
        }
    } else {
        for (student_id, machine_id, source, confirmed, unix) in identity_rows {
            if let Some(student) = roster.iter_mut().find(|st| st.student_id == student_id) {
                student.machine_id = if student.is_absent_or_exempt() {
                    String::new()
                } else {
                    machine_id
                };
                student.identity_source = source;
                student.identity_confirmed = confirmed && !student.machine_id.trim().is_empty();
                student.identity_unix = unix;
            }
        }
    }
    let lobby_open_saved = header
        .as_ref()
        .and_then(|h| h.get(14))
        .map(|v| v == "1")
        .unwrap_or(false);
    let lobby_opened_unix = header
        .as_ref()
        .and_then(|h| h.get(15))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let header = header?;
    let exam_id = header[2].clone();
    let exam = snapshot.or_else(|| exams.iter().find(|e| e.id == exam_id).cloned())?;
    for (machine_id, qid, points, comment) in essay_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student.essay_scores.push((qid, points, comment));
        }
    }
    for (machine_id, violation) in violation_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student.violations.push(violation);
        }
    }
    for (machine_id, unix, kind, detail) in event_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student.events.push((unix, kind, detail));
        }
    }
    for (machine_id, status, message, last, collect, warning) in practical_state_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student.practical_status = status;
            student.practical_message = message;
            student.practical_warning = warning;
            student.practical_last_unix = last;
            student.practical_collect_requested = collect;
        }
    }
    for (machine_id, file) in practical_file_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student.practical_files.push(file);
        }
    }
    for (machine_id, criterion_id, points, comment) in practical_score_rows {
        if let Some(student) = roster
            .iter_mut()
            .find(|s| s.machine_id == machine_id || s.student_id == machine_id)
        {
            student
                .practical_scores
                .push((criterion_id, points, comment));
        }
    }
    if practical.enabled {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let data_dir = if parent
            .file_name()
            .map(|x| x == SESSIONS_DIR)
            .unwrap_or(false)
        {
            parent.parent().unwrap_or(parent)
        } else {
            parent
        };
        for student in &mut roster {
            let mut files = Vec::new();
            let mut missing_saved = Vec::new();
            let mut too_large_for_auto = Vec::new();
            for stored in &student.practical_files {
                match hash_file(&data_dir.join(&stored.saved_relative)) {
                    Ok((len, digest)) if len == stored.size && digest == stored.sha256_hex => {
                        let needed_for_auto = practical.checks.iter().any(|check| {
                            check
                                .relative_path
                                .eq_ignore_ascii_case(&stored.relative_path)
                        });
                        if needed_for_auto && stored.size > 32 * 1024 * 1024 {
                            // Khôi phục cũng không kết luận được như
                            // lúc thu: không hạ thành chưa đạt.
                            too_large_for_auto.push(stored.relative_path.clone());
                        } else if needed_for_auto {
                            if let Ok(data) = std::fs::read(data_dir.join(&stored.saved_relative)) {
                                files.push(PracticalFileData {
                                    relative_path: stored.relative_path.clone(),
                                    data,
                                });
                            }
                        }
                    }
                    _ => missing_saved.push(stored.relative_path.clone()),
                }
            }
            if !student.practical_files.is_empty() {
                let mut evaluation = evaluate_practical(&practical, &files);
                evaluation.present_files.clear();
                evaluation.missing_files.clear();
                for required in &practical.required_files {
                    if student.practical_files.iter().any(|file| {
                        file.relative_path
                            .eq_ignore_ascii_case(&required.relative_path)
                            && file.size >= required.min_bytes.max(1)
                            && !missing_saved
                                .iter()
                                .any(|path| path.eq_ignore_ascii_case(&file.relative_path))
                    }) {
                        evaluation
                            .present_files
                            .push(required.relative_path.clone());
                    } else {
                        evaluation
                            .missing_files
                            .push(required.relative_path.clone());
                    }
                }
                evaluation.complete = evaluation.missing_files.is_empty();
                mark_too_large_checks_inconclusive(
                    &mut evaluation,
                    &practical,
                    &too_large_for_auto,
                );
                student.practical_evaluation = Some(evaluation);
            }
            if !missing_saved.is_empty() {
                student.practical_status = "error".to_string();
                student.practical_message = format!(
                    "Không đọc lại kiểm chứng được bản thực hành đã lưu: {}; không tự xóa bản trên máy học sinh",
                    missing_saved.join(", ")
                );
            }
        }
    }
    let mut session = Session {
        id: header[1].clone(),
        // File ca cũ chưa có cột phòng: rỗng = phòng hiện tại khi
        // khôi phục (lan_server gán ngay lúc khởi động).
        room_name: header.get(12).cloned().unwrap_or_default(),
        expire_broadcast_pending: header.get(13).map(|v| v == "1").unwrap_or(false),
        exam,
        class_name: header[3].clone(),
        duration_mins: header[4].parse().unwrap_or(0),
        started_unix: header[5].parse().unwrap_or(0),
        ends_unix: header[6].parse().unwrap_or(0),
        show_score: header[7] == "1",
        lock_internet: header[8] == "1",
        state: SessionState::parse(&header[9]),
        paused_remaining_secs: header.get(10).and_then(|v| v.parse().ok()).unwrap_or(0),
        key_history,
        roster,
        practical,
        practical_folder,
        starter_data,
        pending_transfer,
        lobby_open: lobby_open_saved && SessionState::parse(&header[9]) == SessionState::Waiting,
        lobby_opened_unix,
        identity_log,
        // File ca cũ chưa có cột mốc nhật ký: mặc định 0.
        journal_watermark: header.get(11).and_then(|v| v.parse().ok()).unwrap_or(0),
    };
    // Phát lại các gói tự lưu đã ghi tăng dần sau bản chụp đầy đủ
    // gần nhất (mất điện/tắt chương trình giữa ca).
    if path.file_name().map(|x| x == SESSION_FILE).unwrap_or(false) {
        if let Some(data_dir) = path.parent() {
            replay_answer_journal(data_dir, &mut session);
        }
    }
    if session.state == SessionState::Running && now_unix() >= session.ends_unix {
        // Máy giáo viên tắt qua mốc hết giờ: khôi phục thành hết giờ,
        // đánh dấu chờ thu mọi máy chưa nộp và đặt cờ chờ phát lệnh
        // thu để luồng nền phát ngay khi khởi động lại, không chờ
        // giáo viên mở panel Kiểm tra.
        session.state = SessionState::Expired;
        session.expire_broadcast_pending = true;
        let practical_enabled = session.practical.enabled;
        for student in &mut session.roster {
            if student.is_absent_or_exempt() {
                continue;
            }
            if !student.submitted {
                student.collect_requested = true;
            }
            if practical_enabled && !practical_verified(student) {
                student.practical_collect_requested = true;
            }
        }
    } else if session.state == SessionState::Expired
        && header.get(13).is_none()
        && session
            .roster
            .iter()
            .any(|student| !student_fully_collected(&session, student))
    {
        // File ca cũ đã hết giờ nhưng chưa có cột cờ chờ phát: coi như
        // lệnh thu chưa chắc đã phát, đặt cờ để luồng nền phát lại
        // một đợt (lệnh thu idempotent, máy đã nộp không bị thu lại).
        session.expire_broadcast_pending = true;
    }
    Some(session)
}

// ---------- XLSX tối thiểu (zip stored + CRC32 tự viết) ----------

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Zip không nén (stored): đủ cho XLSX vài chục dòng, khỏi kéo thêm crate.
fn zip_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    // Ngày DOS cố định 2024-01-01 00:00:00 cho file xuất ổn định.
    const DOS_TIME: u16 = 0;
    const DOS_DATE: u16 = ((2024 - 1980) << 9) | (1 << 5) | 1;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let name = name.as_bytes();
        let crc = crc32(data);
        let offset = out.len() as u32;
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&DOS_TIME.to_le_bytes());
        central.extend_from_slice(&DOS_DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let central_offset = out.len() as u32;
    let central_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // central disk
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn column_name(mut idx: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    name.iter().rev().collect()
}

/// File Word mẫu chuẩn để giáo viên tải về sửa nội dung rồi nhập lại.
/// Nội dung dùng đúng cú pháp phần thi/điểm/câu mà bộ đọc đề hiểu.
pub fn exam_template_docx() -> Vec<u8> {
    let lines = [
        "ĐỀ KIỂM TRA MẪU QLPM-AI",
        "Hướng dẫn: sửa nội dung dưới đây, giữ các thẻ [PHAN|diem=...], [MCQ], [DS], [DIEN], [TL]. Dấu * trước phương án/ý đúng. Câu chưa ghi điểm sẽ chia đều phần điểm còn lại của phần.",
        "[PHAN|diem=6] Phần I. Trắc nghiệm",
        "[MCQ] Câu 1: Bộ nhớ chỉ đọc viết tắt là gì?",
        "A. RAM", "*B. ROM", "C. CPU", "D. SSD",
        "[DS] Câu 2: Xét các ý sau về thư điện tử.",
        "*a) Địa chỉ thư điện tử có dạng tên@tenmien.",
        "b) Thư điện tử chỉ gửi được khi hai máy nối trực tiếp bằng cáp.",
        "*c) Có thể đính kèm tệp vào thư điện tử.",
        "d) Mật khẩu thư điện tử nên chia sẻ cho bạn cùng lớp.",
        "[DIEN] Câu 3: Đơn vị xử lí trung tâm viết tắt là [[CPU]].",
        "[PHAN|diem=4] Phần II. Tự luận",
        "[TL|diem=4] Câu 4: Trình bày vai trò của hệ điều hành và nêu hai việc em làm để bảo vệ tài khoản.",
        "Gợi ý: Quản lí phần cứng, chạy chương trình; đặt mật khẩu mạnh, không chia sẻ mật khẩu, đăng xuất sau khi dùng.",
    ];
    let mut document = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>");
    for line in lines {
        document.push_str(&format!(
            "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            xml_escape(line)
        ));
    }
    document.push_str("</w:body></w:document>");
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    zip_stored(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
    ])
}

fn build_xlsx(rows: &[ExportRow]) -> Vec<u8> {
    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         <sheetData>",
    );
    // Dòng tiêu đề: mọi ô inlineStr.
    sheet.push_str("<row r=\"1\">");
    for (col, title) in EXPORT_HEADER.iter().enumerate() {
        sheet.push_str(&format!(
            "<c r=\"{}1\" t=\"inlineStr\"><is><t>{}</t></is></c>",
            column_name(col),
            xml_escape(title)
        ));
    }
    sheet.push_str("</row>");
    for (row_idx, row) in rows.iter().enumerate() {
        let r = row_idx + 2;
        sheet.push_str(&format!("<row r=\"{r}\">"));
        for (col, cell) in row.cells().iter().enumerate() {
            let reference = format!("{}{r}", column_name(col));
            // STT và điểm thang 10 là ô số thật để Excel tính tiếp được.
            let numeric = if col == 0 {
                Some(row.index.to_string())
            } else if col == 15 {
                row.score10.map(|s| format!("{s:.2}"))
            } else {
                None
            };
            match numeric {
                Some(value) => {
                    sheet.push_str(&format!("<c r=\"{reference}\"><v>{value}</v></c>"))
                }
                None if cell.is_empty() => {
                    sheet.push_str(&format!("<c r=\"{reference}\"/>"))
                }
                None => sheet.push_str(&format!(
                    "<c r=\"{reference}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_escape(cell)
                )),
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
        <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
        </Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
        </Relationships>";
    let workbook = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
        xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
        <sheets><sheet name=\"Diem kiem tra\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
    let workbook_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
        </Relationships>";
    zip_stored(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
}

include!("exam_grading.rs");
include!("exam_bank.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_round_trip() {
        for raw in ["", "thường", "a\tb\nc\rd\\e", "\\t không phải tab"] {
            assert_eq!(unesc(&esc(raw)), raw);
        }
    }

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn milli_and_score10_formatting() {
        assert_eq!(milli_json(2000), "2");
        assert_eq!(milli_json(1500), "1.5");
        assert_eq!(milli_json(250), "0.25");
        assert_eq!(milli_json(0), "0");
        assert_eq!(score10(7500, 10000), 7.5);
        assert_eq!(score10(1, 3), 3.33);
        assert_eq!(score10(5, 0), 0.0);
    }

    #[test]
    fn xlsx_is_a_zip_with_sheet() {
        let bytes = build_xlsx(&[]);
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("xl/worksheets/sheet1.xml"));
        assert!(text.contains("Điểm thang 10"));
    }

    #[test]
    fn column_names() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(27), "AB");
    }

    #[test]
    fn multi_session_absent_exempt_migration_and_update_no_duplicate() {
        let (manager, dir) = temp_manager("multi-session");
        let exam_id=manager.save_exam("Đề nhiều ca","Tin học","7","[PHAN|diem=6] Phần I. Trắc nghiệm\n[MCQ] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n[PHAN|diem=4] Phần II. Tự luận\n[TL] Câu 2: Trình bày.\n",Vec::new()).unwrap();
        // Cập nhật đúng mã, không sinh đề trùng.
        let same=manager.update_exam(&exam_id,"Đề nhiều ca (sửa)","Tin học","7","[MCQ|diem=6] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n[TL|diem=4] Câu 2: Trình bày rõ hơn.\n",Vec::new()).unwrap();
        assert_eq!(same, exam_id);
        assert_eq!(manager.list_exams_json().matches("\"id\":").count(), 1);
        let roster_a = vec![
            (
                "HS01".into(),
                "Có Mặt".into(),
                "MAY01".into(),
                "present".into(),
            ),
            ("HS02".into(), "Vắng Mặt".into(), "".into(), "absent".into()),
            ("HS03".into(), "Miễn Thi".into(), "".into(), "exempt".into()),
        ];
        let session_a = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A1",
                15,
                true,
                false,
                roster_a,
                PracticalConfig::default(),
                Vec::new(),
                false,
            )
            .unwrap();
        manager
            .record_answer(
                "MAY01",
                &session_a,
                1,
                vec![Answer {
                    qid: "q2".into(),
                    values: vec![],
                    text: "Bài tự luận lớp A".into(),
                }],
                true,
                0,
            )
            .unwrap();
        assert_eq!(
            manager.finish(false).unwrap(),
            (true, 0),
            "vắng/miễn thi không chặn kết thúc"
        );
        assert_eq!(manager.session_state().as_deref(), Some("finished"));
        let csv = manager.export_csv();
        let pos_a = csv.find("Có Mặt").unwrap();
        let pos_b = csv.find("Vắng Mặt").unwrap();
        let pos_c = csv.find("Miễn Thi").unwrap();
        assert!(
            pos_a < pos_b && pos_b < pos_c,
            "giữ thứ tự danh sách: {csv}"
        );
        assert!(csv.contains("Vắng") && csv.contains("Miễn thi"), "{csv}");
        // Tiết sau lớp B phát đề: ca A còn nguyên để tối chấm.
        let session_b = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A2",
                15,
                true,
                false,
                vec![(
                    "HS11".into(),
                    "Lớp B".into(),
                    "MAY01".into(),
                    "present".into(),
                )],
                PracticalConfig::default(),
                Vec::new(),
                false,
            )
            .unwrap();
        assert_ne!(session_a, session_b);
        let sessions = manager.sessions_json();
        assert!(
            sessions.contains("7A1") && sessions.contains("7A2"),
            "{sessions}"
        );
        // Đang chạy ca B thì không chọn lại ca A / không mở ca thứ hai cùng phòng.
        assert!(manager
            .select_session(&session_a, false, "Phòng 1")
            .is_err());
        assert!(manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A3",
                15,
                true,
                false,
                vec![(
                    "HS21".into(),
                    "Lớp C".into(),
                    "MAY02".into(),
                    "present".into()
                )],
                PracticalConfig::default(),
                Vec::new(),
                false
            )
            .is_err());
        // Tạo sẵn ca chờ nối tiết cùng phòng khi ca B đang chạy: ca B
        // vẫn là ca đang chọn, ca chờ lưu riêng.
        let waiting_next = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A5",
                15,
                true,
                false,
                vec![(
                    "HS41".into(),
                    "Nối Tiết".into(),
                    "MAY04".into(),
                    "present".into(),
                )],
                PracticalConfig::default(),
                Vec::new(),
                true,
            )
            .unwrap();
        assert_eq!(manager.session_state().as_deref(), Some("running"));
        assert!(manager.sessions_json().contains("7A5"));
        assert!(!manager.has_unfinished_session() == false);
        manager
            .record_answer("MAY01", &session_b, 1, vec![], true, 0)
            .unwrap();
        assert_eq!(manager.finish(false).unwrap(), (true, 0));
        assert_eq!(manager.session_state().as_deref(), Some("finished"));
        assert!(!manager
            .select_session(&session_a, false, "Phòng 1")
            .unwrap());
        assert!(manager.essay_queue_json().contains("Bài tự luận lớp A"));
        // Ca chờ tạo trước, mở sau.
        let waiting = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A4",
                15,
                true,
                false,
                vec![(
                    "HS31".into(),
                    "Chờ Mở".into(),
                    "MAY03".into(),
                    "present".into(),
                )],
                PracticalConfig::default(),
                Vec::new(),
                true,
            )
            .unwrap();
        assert_eq!(manager.session_state().as_deref(), Some("waiting"));
        assert!(manager.start_payloads_for_room(Some("Phòng 1")).is_empty());
        assert!(manager.select_session(&waiting, true, "Phòng 1").unwrap());
        assert_eq!(manager.session_state().as_deref(), Some("running"));
        // Mở ca chờ sai phòng bị chặn; xóa ca chờ/đã kết thúc được,
        // ca đang chạy không xóa được.
        assert!(manager.delete_session(&waiting).is_err());
        assert!(manager
            .select_session(&waiting_next, true, "Phòng 2")
            .is_err());
        manager.delete_session(&waiting_next).unwrap();
        assert!(!manager.sessions_json().contains("7A5"));
        // Di trú: xóa thư mục ca riêng, chỉ còn exam_session.txt cũ -> mở lại tự tạo bản riêng, không mất bài.
        let _ = std::fs::remove_dir_all(dir.join(SESSIONS_DIR));
        let restored = ExamManager::new(dir.clone());
        assert!(dir.join(SESSIONS_DIR).exists());
        assert!(restored.sessions_json().contains("7A4"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exam_template_docx_is_valid_zip() {
        let bytes = exam_template_docx();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("word/document.xml"));
        assert!(text.contains("PHAN|diem=6"));
    }

    fn temp_manager(tag: &str) -> (ExamManager, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "qlpm-exam2-{tag}-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (ExamManager::new(dir.clone()), dir)
    }

    const EXAM2_TEXT: &str = "\
[MULTI|diem=2] Câu 1: Bộ nhớ trong gồm?
*A. RAM  B. Ổ cứng  *C. ROM  D. Chuột
[MATCH|diem=2] Câu 2: Ghép nối.
1. CPU = Bộ xử lý trung tâm
2. RAM = Bộ nhớ tạm
[MCQ|diem=1] Câu 3: Thủ đô?
A. Huế  *B. Hà Nội
";

    fn started_manager(tag: &str) -> (ExamManager, PathBuf, String) {
        let (manager, dir) = temp_manager(tag);
        let exam_id = manager
            .save_exam("Kiểm tra đợt 2", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        let session_id = manager
            .create_session(
                &exam_id,
                "7A9",
                15,
                true,
                true,
                vec![
                    ("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into()),
                    ("HS02".into(), "Trần Thị B".into(), "MAY02".into()),
                ],
            )
            .unwrap();
        (manager, dir, session_id)
    }

    /// Bài làm như máy học sinh gửi thật: mã phương án gốc đổi thành token
    /// mờ theo seed của đúng máy đó (máy giáo viên dịch ngược khi nhận).
    fn tok_ans(manager: &ExamManager, machine_id: &str, qid: &str, orig_ids: &[&str]) -> Answer {
        let seed = {
            let inner = manager.lock();
            inner
                .session
                .as_ref()
                .unwrap()
                .roster
                .iter()
                .find(|r| r.machine_id == machine_id)
                .unwrap()
                .seed
        };
        Answer {
            qid: qid.into(),
            values: orig_ids
                .iter()
                .map(|id| qlpm_common::exam::option_token(seed, qid, id))
                .collect(),
            text: String::new(),
        }
    }

    #[test]
    fn lobby_claim_duplicate_unlock_preassign_absent_and_start_together() {
        let (manager, dir) = temp_manager("lobby-b");
        let exam_id = manager
            .save_exam("Kiểm tra phòng chờ", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        let session_id = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A9",
                15,
                true,
                false,
                vec![
                    (
                        "HS01".into(),
                        "Nguyễn Văn A".into(),
                        "MAY01".into(),
                        "present".into(),
                    ),
                    (
                        "HS02".into(),
                        "Trần Thị B".into(),
                        "".into(),
                        "present".into(),
                    ),
                    ("HS03".into(), "Vắng Mặt".into(), "".into(), "absent".into()),
                    ("HS04".into(), "Miễn Thi".into(), "".into(), "exempt".into()),
                    (
                        "HS05".into(),
                        "Lê Văn E".into(),
                        "".into(),
                        "present".into(),
                    ),
                ],
                PracticalConfig::default(),
                Vec::new(),
                true,
            )
            .unwrap();
        let station = |machine_id: &str, number: &str, checkin: &str| StationInfo {
            machine_id: machine_id.to_string(),
            online: true,
            exam_cap: true,
            exam_v2_cap: true,
            exam_v3_cap: true,
            exam_v4_cap: true,
            machine_number: number.to_string(),
            checkin_name: checkin.to_string(),
            ..StationInfo::default()
        };
        let stations = vec![
            station("MAY01", "1", ""),
            station("MAY02", "2", "Tran Thi B (7A9)"),
            station("MAY03", "3", ""),
            station("MAY05", "5", ""),
            station("MAY06", "6", ""),
            station("MAY07", "7", ""),
        ];
        // Sai phòng không mở được; đúng phòng mở, gán trước giữ chỗ.
        assert!(manager.open_lobby("Phòng 2").is_err());
        assert_eq!(manager.open_lobby("Phòng 1").unwrap(), session_id);
        let payload_may01 = manager
            .lobby_payload_for("Phòng 1", "MAY01", &stations)
            .unwrap();
        assert!(
            payload_may01.contains("\"assigned\":{\"student_id\":\"HS01\""),
            "{payload_may01}"
        );
        assert!(
            payload_may01.contains("\"machine_number\":\"1\""),
            "{payload_may01}"
        );
        // Gợi ý điểm danh gấp dấu khớp duy nhất; vắng/miễn không chọn được.
        let payload_may02 = manager
            .lobby_payload_for("Phòng 1", "MAY02", &stations)
            .unwrap();
        assert!(
            payload_may02.contains("\"suggested_student_id\":\"HS02\""),
            "{payload_may02}"
        );
        assert!(payload_may02.contains("\"student_id\":\"HS03\",\"name\":\"Vắng Mặt\",\"attendance_status\":\"absent\",\"status\":\"absent\",\"selectable\":false"), "{payload_may02}");
        assert!(
            payload_may02.contains("\"status\":\"exempt\",\"selectable\":false"),
            "{payload_may02}"
        );
        // Vắng/miễn thi bấm chọn đều bị từ chối, có ghi nhật ký.
        for absent_id in ["HS03", "HS04"] {
            let outcome =
                manager.claim_identity("Phòng 1", "MAY03", &session_id, absent_id, &stations);
            assert!(!outcome.accepted, "{absent_id}: {}", outcome.message);
        }
        // Hai máy chọn cùng một tên đồng thời: chỉ một máy được nhận.
        let shared = std::sync::Arc::new(manager);
        let mut handles = Vec::new();
        for machine in ["MAY02", "MAY03"] {
            let shared = std::sync::Arc::clone(&shared);
            let session_id = session_id.clone();
            let stations = stations.clone();
            handles.push(std::thread::spawn(move || {
                let outcome =
                    shared.claim_identity("Phòng 1", machine, &session_id, "HS02", &stations);
                (machine.to_string(), outcome.accepted, outcome.message)
            }));
        }
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(
            results.iter().filter(|(_, accepted, _)| *accepted).count(),
            1,
            "{results:?}"
        );
        assert!(
            results.iter().any(
                |(_, accepted, message)| !accepted && message.contains("đã được chọn ở máy số")
            ),
            "{results:?}"
        );
        let manager =
            std::sync::Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("manager còn tham chiếu"));
        // Tên gán trước bị khóa cho máy khác; đúng máy xác nhận được.
        let wrong = manager.claim_identity("Phòng 1", "MAY06", &session_id, "HS01", &stations);
        assert!(
            !wrong.accepted && wrong.message.contains("máy số 1"),
            "{}",
            wrong.message
        );
        let confirmed = manager.claim_identity("Phòng 1", "MAY01", &session_id, "HS01", &stations);
        assert!(confirmed.accepted, "{}", confirmed.message);
        // Giáo viên chuyển HS02 sang máy tốt MAY07: phải xác nhận lại.
        let old = manager
            .teacher_assign_identity("HS02", "MAY07", false)
            .unwrap();
        assert!(matches!(old.as_deref(), Some("MAY02" | "MAY03")), "{old:?}");
        assert!(
            manager.start_lobby("Phòng 1").is_err(),
            "HS02 chưa xác nhận lại + HS05 chưa chọn"
        );
        let payload_may07 = manager
            .lobby_payload_for("Phòng 1", "MAY07", &stations)
            .unwrap();
        assert!(
            payload_may07.contains("\"assigned\":{\"student_id\":\"HS02\""),
            "{payload_may07}"
        );
        assert!(
            manager
                .claim_identity("Phòng 1", "MAY07", &session_id, "HS02", &stations)
                .accepted
        );
        // Gán HS05 vào máy đã có người bị chặn; gán máy trống chưa xác
        // nhận thì chưa bắt đầu được; mở khóa chọn nhầm rồi chọn lại.
        assert!(manager
            .teacher_assign_identity("HS05", "MAY01", false)
            .is_err());
        manager
            .teacher_assign_identity("HS05", "MAY05", false)
            .unwrap();
        assert!(manager
            .start_lobby("Phòng 1")
            .unwrap_err()
            .contains("chưa xác nhận"));
        assert_eq!(
            manager.unlock_identity("HS05").unwrap().as_deref(),
            Some("MAY05")
        );
        assert!(
            manager
                .claim_identity("Phòng 1", "MAY06", &session_id, "HS05", &stations)
                .accepted
        );
        // Chọn nhầm máy: giáo viên mở khóa, tên hết khóa trùng.
        assert_eq!(
            manager.unlock_identity("HS05").unwrap().as_deref(),
            Some("MAY06")
        );
        // Đánh dấu vắng gỡ gắn máy + không chọn được; có mặt lại chọn được.
        assert!(
            manager
                .claim_identity("Phòng 1", "MAY05", &session_id, "HS05", &stations)
                .accepted
        );
        manager.set_lobby_attendance("HS05", "absent").unwrap();
        assert!(
            !manager
                .claim_identity("Phòng 1", "MAY05", &session_id, "HS05", &stations)
                .accepted
        );
        manager.set_lobby_attendance("HS05", "present").unwrap();
        assert!(
            manager
                .claim_identity("Phòng 1", "MAY05", &session_id, "HS05", &stations)
                .accepted
        );
        // Khôi phục sau khởi động lại máy giáo viên: phòng chờ + xác
        // nhận + nhật ký danh tính còn nguyên.
        let restored = ExamManager::new(dir.clone());
        assert_eq!(restored.lobby_state(), Some((session_id.clone(), true)));
        let restored_json = restored.session_json(&stations);
        assert!(
            restored_json.contains("\"lobby_open\":true"),
            "{restored_json}"
        );
        assert!(
            restored_json.contains("\"identity_status\":\"claimed\""),
            "{restored_json}"
        );
        assert!(
            restored_json.contains("Nhật ký") || restored_json.contains("identity_log"),
            "{restored_json}"
        );
        drop(restored);
        // Bắt đầu đồng loạt: đủ xác nhận mới chạy, vắng/miễn không chặn.
        let (started_id, machines) = manager.start_lobby("Phòng 1").unwrap();
        assert_eq!(started_id, session_id);
        assert_eq!(machines.len(), 3, "{machines:?}");
        assert_eq!(manager.session_state().as_deref(), Some("running"));
        assert_eq!(manager.lobby_state(), Some((session_id.clone(), false)));
        assert_eq!(manager.start_payloads_for_room(Some("Phòng 1")).len(), 3);
        let json = manager.session_json(&stations);
        for kind in [
            "lobby_open",
            "claim_rejected",
            "teacher_transfer",
            "unlock",
            "attendance",
            "lobby_start",
        ] {
            assert!(
                json.contains(&format!("\"kind\":\"{kind}\"")),
                "thiếu nhật ký {kind}: {json}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_submit_manual_score_and_essay_stats_regressions() {
        let (manager, dir) = temp_manager("regressions");
        let exam_id = manager
            .save_exam(
                "Đề hồi quy",
                "Tin học",
                "7",
                "[MCQ|diem=5] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n[TL|diem=5] Câu 2: Trình bày.\n",
                Vec::new(),
            )
            .unwrap();
        let session_id = manager
            .create_session(
                &exam_id,
                "7A9",
                15,
                true,
                false,
                vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
            )
            .unwrap();
        let essay = |text: &str| Answer {
            qid: "q2".into(),
            values: Vec::new(),
            text: text.into(),
        };
        manager
            .record_answer(
                "MAY01",
                &session_id,
                1,
                vec![tok_ans(&manager, "MAY01", "q1", &["B"]), essay("bản một")],
                false,
                0,
            )
            .unwrap();
        manager.set_essay_score("MAY01", "q2", 4000, "tốt").unwrap();
        // Học sinh sửa tự luận: điểm tay của bản cũ bị xóa.
        manager
            .record_answer(
                "MAY01",
                &session_id,
                2,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["B"]),
                    essay("bản hai khác hẳn"),
                ],
                false,
                0,
            )
            .unwrap();
        assert!(manager.essay_queue_json().contains("\"points_milli\":null"));
        // Thống kê: tự luận chờ chấm là pending, không phải partial/0%.
        let stats = manager.stats_json();
        assert!(stats.contains("\"pending\":1"), "{stats}");
        assert!(stats.contains("Chờ chấm tự luận"), "{stats}");
        // Nộp rồi nộp trùng cùng seq: vẫn xác nhận submitted.
        let (ok, code) = manager
            .record_answer(
                "MAY01",
                &session_id,
                3,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["B"]),
                    essay("bản hai khác hẳn"),
                ],
                true,
                0,
            )
            .unwrap();
        assert!(ok && code == "submitted");
        let (ok, code) = manager
            .record_answer(
                "MAY01",
                &session_id,
                3,
                vec![tok_ans(&manager, "MAY01", "q1", &["A"]), essay("sửa lén")],
                true,
                0,
            )
            .unwrap();
        assert!(ok && code == "submitted", "nộp trùng phải được xác nhận");
        assert!(manager.export_csv().contains("Nguyễn Văn A"));
        // CSV chống công thức độc.
        assert_eq!(csv_cell("=2+5"), "'=2+5");
        assert_eq!(csv_cell(" @SUM(A1)"), "' @SUM(A1)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pause_resume_transfer_reopen_keep_answers_and_seed() {
        let (manager, dir, session_id) = started_manager("pause");
        manager
            .record_answer(
                "MAY01",
                &session_id,
                10,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["A", "C"]),
                    tok_ans(&manager, "MAY01", "q3", &["B"]),
                ],
                false,
                0,
            )
            .unwrap();
        let seed_payload = manager
            .start_payloads()
            .into_iter()
            .find(|p| p.0 == "MAY01")
            .unwrap()
            .6;
        // Tạm dừng đóng băng thời gian; tiếp tục chạy lại.
        let remaining = manager.pause().unwrap();
        assert!(remaining > 0 && remaining <= 15 * 60);
        assert_eq!(manager.paused_remaining(), Some(remaining));
        assert!(manager.pause().is_err());
        // Tự lưu đến muộn lúc tạm dừng vẫn được nhận.
        manager
            .record_answer(
                "MAY01",
                &session_id,
                11,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["A", "C"]),
                    tok_ans(&manager, "MAY01", "q3", &["B"]),
                ],
                false,
                0,
            )
            .unwrap();
        manager.resume().unwrap();
        assert_eq!(manager.paused_remaining(), None);
        // Chuyển hai pha sang máy trống: pha 1 chưa đổi danh sách lớp,
        // thu/niêm phong ở máy cũ xong mới chốt; giữ bài + đề đã đảo.
        assert!(manager.begin_transfer("MAY01", "MAY02", "").is_err());
        manager
            .begin_transfer("MAY01", "MAY09", "Máy hỏng chuột")
            .unwrap();
        assert!(manager.start_payloads().iter().any(|p| p.0 == "MAY01"));
        assert!(!manager.transfer_ready("MAY01"));
        manager
            .record_answer(
                "MAY01",
                &session_id,
                12,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["A", "C"]),
                    tok_ans(&manager, "MAY01", "q3", &["B"]),
                ],
                true,
                0,
            )
            .unwrap();
        assert!(manager.transfer_ready("MAY01"));
        manager
            .commit_transfer("MAY01", "MAY09", "Máy hỏng chuột", false)
            .unwrap();
        let moved = manager
            .start_payloads()
            .into_iter()
            .find(|p| p.0 == "MAY09")
            .unwrap();
        assert_eq!(moved.6, seed_payload);
        // Máy cũ không còn nhận bài.
        assert!(manager
            .record_answer("MAY01", &session_id, 99, vec![], false, 0)
            .is_err());
        // Nộp rồi mở lại.
        manager
            .record_answer(
                "MAY09",
                &session_id,
                20,
                vec![
                    tok_ans(&manager, "MAY09", "q1", &["A", "C"]),
                    tok_ans(&manager, "MAY09", "q3", &["B"]),
                ],
                true,
                0,
            )
            .unwrap();
        assert!(manager.begin_transfer("MAY09", "MAY10", "").is_err());
        manager.reopen("MAY09").unwrap();
        let status = manager.session_json(&[]);
        assert!(status.contains("\"submitted\":false"), "{status}");
        // Khôi phục từ đĩa giữ chuyển máy + sự kiện.
        let restored = ExamManager::new(dir.clone());
        let status = restored.session_json(&[]);
        assert!(status.contains("MAY09"), "{status}");
        let appeal = restored.appeal_html("MAY09").unwrap();
        assert!(
            appeal.contains("chốt chuyển bài từ máy MAY01 sang máy MAY09"),
            "{appeal}"
        );
        assert!(appeal.contains("mở lại bài trên máy MAY09"), "{appeal}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn violations_record_handle_and_persist_without_cancelling() {
        let (manager, dir, session_id) = started_manager("vio");
        manager
            .record_violation(
                "MAY01",
                &session_id,
                7,
                "Thử mở DevTools",
                "chrome.exe",
                "Trang web",
            )
            .unwrap();
        manager
            .record_violation(
                "MAY01",
                &session_id,
                1,
                "Chuyển cửa sổ",
                "explorer.exe",
                "Desktop",
            )
            .unwrap();
        let json = manager.violations_json();
        assert!(json.contains("Thử mở DevTools"), "{json}");
        assert!(json.contains("\"severity\":3"), "{json}");
        assert!(json.contains("chrome.exe"), "{json}");
        // Bài vẫn nộp được bình thường (không tự hủy).
        manager
            .record_answer(
                "MAY01",
                &session_id,
                5,
                vec![tok_ans(&manager, "MAY01", "q3", &["B"])],
                true,
                1,
            )
            .unwrap();
        // Xử lí vi phạm.
        let id = {
            let inner = manager.lock();
            inner.session.as_ref().unwrap().roster[0].violations[0]
                .id
                .clone()
        };
        manager
            .handle_violation("MAY01", &id, "reviewed", "Đã nhắc nhở")
            .unwrap();
        let restored = ExamManager::new(dir.clone());
        let json = restored.violations_json();
        assert!(json.contains("Đã nhắc nhở"), "{json}");
        assert!(json.contains("\"status\":\"reviewed\""), "{json}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn correct_answer_regrades_with_history_and_stats_appeal() {
        let (manager, dir, session_id) = started_manager("regrade");
        // HS01 đúng hết multi + matching bằng token, HS02 chọn nhiễu.
        let payloads = manager.start_payloads();
        assert_eq!(payloads.len(), 2);
        let seed = {
            let inner = manager.lock();
            inner.session.as_ref().unwrap().roster[0].seed
        };
        let matching_token_answers = vec![
            tok_ans(&manager, "MAY01", "q1", &["A", "C"]),
            Answer {
                qid: "q2".into(),
                values: vec![
                    format!(
                        "{}={}",
                        qlpm_common::exam::option_token(seed, "q2", "1"),
                        qlpm_common::exam::matching_token(seed, "q2", "a")
                    ),
                    format!(
                        "{}={}",
                        qlpm_common::exam::option_token(seed, "q2", "2"),
                        qlpm_common::exam::matching_token(seed, "q2", "b")
                    ),
                ],
                text: String::new(),
            },
            tok_ans(&manager, "MAY01", "q3", &["A"]), // đáp án gốc B, sẽ sửa thành A
        ];
        manager
            .record_answer("MAY01", &session_id, 10, matching_token_answers, true, 0)
            .unwrap();
        manager
            .record_answer(
                "MAY02",
                &session_id,
                10,
                vec![
                    tok_ans(&manager, "MAY02", "q1", &["B", "D"]),
                    tok_ans(&manager, "MAY02", "q3", &["B"]),
                ],
                true,
                0,
            )
            .unwrap();
        let before = manager.session_json(&[]);
        assert!(before.contains("\"total_milli\":4000"), "{before}");
        // Sửa đáp án câu 3 từ B thành A + chấm lại.
        let summary = manager
            .correct_answer("q3", "A", "Đề in nhầm đáp án, tổ chuyên môn xác nhận")
            .unwrap();
        assert!(summary.contains("2/2 học sinh thay đổi điểm"), "{summary}");
        let after = manager.session_json(&[]);
        assert!(after.contains("\"total_milli\":5000"), "{after}");
        assert!(after.contains("\"key_changes\":1"), "{after}");
        // Lịch sử giữ điểm cũ/mới + lí do, khôi phục được.
        let restored = ExamManager::new(dir.clone());
        let questions = restored.session_questions_json();
        assert!(questions.contains("Đề in nhầm đáp án"), "{questions}");
        let appeal = restored.appeal_html("MAY01").unwrap();
        assert!(appeal.contains("Lịch sử sửa đáp án"), "{appeal}");
        assert!(
            appeal.contains("4000") || appeal.contains("4 → 5") || appeal.contains("4"),
            "{appeal}"
        );
        assert!(appeal.contains("Nguyễn Văn A"), "{appeal}");
        // Thống kê: câu 1 có đáp án gây nhiễu B/D, độ khó tính được.
        let stats = restored.stats_json();
        assert!(stats.contains("\"students_counted\":2"), "{stats}");
        assert!(stats.contains("gây nhiễu"), "{stats}");
        assert!(stats.contains("\"avg_pct\""), "{stats}");
        // Sửa đáp án không lí do / trùng đáp án bị chặn.
        assert!(manager.correct_answer("q3", "B", "").is_err());
        assert!(manager.correct_answer("q3", "A", "lặp").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readiness_detail_reasons() {
        let (manager, dir) = temp_manager("ready");
        let exam_id = manager
            .save_exam("Kiểm tra đợt 2", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        let roster = vec![
            ("HS01".into(), "A".into(), "MAY01".into()),
            ("HS02".into(), "B".into(), "MAY02".into()),
        ];
        let stations = vec![
            StationInfo {
                machine_id: "MAY01".into(),
                online: true,
                exam_cap: true,
                exam_v2_cap: false,
                version: "1.4.0".into(),
                hostname: "MAY01".into(),
                user_name: "hs01".into(),
                last_seen_unix: Some(now_unix()),
                ..Default::default()
            },
            StationInfo {
                machine_id: "MAY02".into(),
                online: true,
                exam_cap: true,
                exam_v2_cap: true,
                version: "1.5.0".into(),
                hostname: "MAY02".into(),
                user_name: "hs02".into(),
                locked: true,
                last_seen_unix: Some(now_unix()),
                ..Default::default()
            },
        ];
        // MAY02 đồng hồ lệch + thiếu WebView2 qua gói dò.
        manager.record_probe(
            "MAY02",
            ProbeReport {
                probe_id: "probe-1".into(),
                agent_version: "1.5.0".into(),
                exam_active: false,
                session_id: String::new(),
                payload_images: 0,
                payload_image_bytes: 0,
                webview_ok: false,
                clock_unix: now_unix() - 3600,
                user_name: "hs02".into(),
                hostname: "MAY02".into(),
                internet_locked: false,
                usb_locked: false,
                screen_locked: true,
                received_unix: 0,
            },
        );
        let json = manager.readiness_json(&exam_id, &roster, &stations);
        assert!(json.contains("\"ready\":false"), "{json}");
        assert!(json.contains("chưa hỗ trợ"), "{json}");
        assert!(json.contains("WebView2"), "{json}");
        assert!(json.contains("lệch 3600 giây"), "{json}");
        assert!(json.contains("màn hình"), "{json}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clock_skew_measured_at_probe_receipt_not_readiness_view() {
        let probe = |clock_unix: i64, received_unix: i64| ProbeReport {
            probe_id: "probe-1".into(),
            agent_version: "1.7.0".into(),
            exam_active: false,
            session_id: String::new(),
            payload_images: 0,
            payload_image_bytes: 0,
            webview_ok: true,
            clock_unix,
            user_name: "hs".into(),
            hostname: "MAY01".into(),
            internet_locked: false,
            usb_locked: false,
            screen_locked: false,
            received_unix,
        };
        // Gói dò nhận lúc 1_000_000, đồng hồ máy học sinh nhanh 5 giây;
        // thầy xem readiness 240 giây sau (gói còn hạn 300 giây): lệch
        // vẫn là 5 giây, không phải 235 giây fail oan.
        assert_eq!(clock_skew_secs(&probe(1_000_005, 1_000_000), 1_000_240), 5);
        // Đồng hồ chậm thật 3600 giây vẫn đo đúng dù xem muộn.
        assert_eq!(
            clock_skew_secs(&probe(1_000_000 - 3600, 1_000_000), 1_000_240),
            3600
        );
        // Chưa đóng dấu nhận (0): tạm so với thời điểm hiện tại.
        assert_eq!(clock_skew_secs(&probe(1_000_010, 0), 1_000_000), 10);
    }

    #[test]
    fn split_agent_warning_separates_lock_warning_from_errors() {
        let (detail, warning) = split_agent_warning(
            "Đã gửi 2 file thực hành về máy giáo viên. Cảnh báo (không phải lỗi thu bài): ứng dụng đang mở file (còn file khóa ~$iLam.docx).",
        );
        assert_eq!(detail, "Đã gửi 2 file thực hành về máy giáo viên");
        assert!(
            warning.starts_with("Cảnh báo (không phải lỗi thu bài):"),
            "{warning}"
        );
        let (detail, warning) = split_agent_warning(
            "thiếu file bắt buộc: BaiLam.docx; Cảnh báo (không phải lỗi thu bài): còn file khóa .~lock.BaiLam.docx#",
        );
        assert_eq!(detail, "thiếu file bắt buộc: BaiLam.docx");
        assert!(warning.contains(".~lock.BaiLam.docx#"), "{warning}");
        let (detail, warning) = split_agent_warning("thiếu file");
        assert_eq!(detail, "thiếu file");
        assert!(warning.is_empty());
    }

    #[test]
    fn too_large_file_checks_become_inconclusive_counted_once() {
        use qlpm_common::practical::{PracticalCheck, PracticalCheckResult, PracticalCriterion};
        let check = |id: &str, path: &str| PracticalCheck {
            id: id.into(),
            criterion_id: "c1".into(),
            label: id.into(),
            kind: "text_contains".into(),
            relative_path: path.into(),
            sheet: String::new(),
            cell: String::new(),
            expected: "x".into(),
            points_milli: 1000,
        };
        let config = PracticalConfig {
            enabled: true,
            criteria: vec![PracticalCriterion {
                id: "c1".into(),
                label: "Tiêu chí".into(),
                max_milli: 4000,
            }],
            checks: vec![
                check("k1", "Lon.docx"),
                check("k2", "lon.DOCX"),
                check("k3", "Khac.docx"),
                check("k4", "Khac.docx"),
            ],
            ..Default::default()
        };
        let result = |id: &str, status: PracticalCheckStatus, points: i64| PracticalCheckResult {
            check_id: id.into(),
            criterion_id: "c1".into(),
            label: id.into(),
            passed: status == PracticalCheckStatus::Passed,
            status,
            detail: "cũ".into(),
            points_milli: points,
            max_milli: 1000,
        };
        let mut evaluation = PracticalEvaluation {
            complete: true,
            results: vec![
                result("k1", PracticalCheckStatus::Failed, 0),
                // Đã không kết luận từ trước: không đếm trùng.
                result("k2", PracticalCheckStatus::Inconclusive, 0),
                result("k3", PracticalCheckStatus::Inconclusive, 0),
                result("k4", PracticalCheckStatus::Passed, 1000),
            ],
            inconclusive_checks: 2,
            ..Default::default()
        };
        mark_too_large_checks_inconclusive(&mut evaluation, &config, &["Lon.docx".to_string()]);
        assert_eq!(evaluation.inconclusive_checks, 3, "{evaluation:?}");
        assert_eq!(
            evaluation.results[0].status,
            PracticalCheckStatus::Inconclusive
        );
        assert!(!evaluation.results[0].passed);
        assert_eq!(evaluation.results[0].points_milli, 0);
        assert!(
            evaluation.results[0]
                .detail
                .starts_with("Không kết luận được:"),
            "{}",
            evaluation.results[0].detail
        );
        assert_eq!(evaluation.results[3].status, PracticalCheckStatus::Passed);
        assert_eq!(evaluation.auto_milli, 1000);
    }

    #[test]
    fn practical_collect_grade_persist_and_missing_keeps_student_copy() {
        let (manager, dir) = temp_manager("practical");
        let exam_id = manager
            .save_exam("Kiểm tra hỗn hợp", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        let config = PracticalConfig {
            enabled: true,
            instructions: "Làm BaiLam.txt".into(),
            theory_points_milli: 5000,
            practical_points_milli: 5000,
            allowed_apps: vec!["word".into()],
            lock_internet: true,
            lock_usb: true,
            block_other_apps: true,
            autosave_secs: 60,
            required_files: vec![qlpm_common::practical::RequiredFile {
                relative_path: "BaiLam.txt".into(),
                min_bytes: 1,
            }],
            starter_files: Vec::new(),
            criteria: vec![qlpm_common::practical::PracticalCriterion {
                id: "c1".into(),
                label: "Hoàn thành file".into(),
                max_milli: 5000,
            }],
            checks: vec![qlpm_common::practical::PracticalCheck {
                id: "k1".into(),
                criterion_id: "c1".into(),
                label: "Có nội dung BÀI LÀM".into(),
                kind: "text_contains".into(),
                relative_path: "BaiLam.txt".into(),
                sheet: String::new(),
                cell: String::new(),
                expected: "BÀI LÀM".into(),
                points_milli: 5000,
            }],
        };
        let session_id = manager
            .create_session_with_practical(
                &exam_id,
                "7A9",
                15,
                false,
                true,
                vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
                config,
                vec![PracticalFileData {
                    relative_path: "DuLieu.txt".into(),
                    data: b"du lieu".to_vec(),
                }],
            )
            .unwrap();
        let payload = manager.start_payloads()[0].6.clone();
        assert!(
            payload.contains("\"practical\":{\"enabled\":true"),
            "{payload}"
        );
        assert_eq!(manager.practical_start_payloads(None)[0].5.len(), 1);

        // Thiếu file bắt buộc: không trả manifest xóa.
        let empty = manager
            .record_practical_manifest("MAY01", &session_id, "t-empty", 3, false, "", "thiếu file")
            .unwrap();
        assert!(!empty.complete);
        assert!(empty.delete_manifest.is_none());
        assert!(empty.message.contains("KHÔNG xóa"), "{}", empty.message);
        assert!(manager.accept_practical_auto("MAY01").is_err());
        assert_eq!(manager.finish(false).unwrap(), (false, 1));
        assert_eq!(manager.session_state().as_deref(), Some("closing"));
        assert!(manager.active_lock_internet());

        // Đủ file: lưu, kiểm chứng và chỉ khi đó mới trả manifest xóa.
        let data = "BÀI LÀM của học sinh".as_bytes();
        let sha = hex_encode(&qlpm_common::crypto::sha256(data));
        manager
            .record_practical_chunk(
                "MAY01",
                &session_id,
                "t-full",
                "BaiLam.txt",
                0,
                data.len() as u64,
                &sha,
                data,
            )
            .unwrap();
        let manifest = format!("BaiLam.txt\t{}\t{sha}", data.len());
        // Lượt thu trọn kèm cảnh báo file khóa: cảnh báo hiện riêng
        // cho giáo viên, không làm lượt thu thành chưa trọn/lỗi.
        let warning = "Cảnh báo (không phải lỗi thu bài): ứng dụng đang mở file (còn file khóa ~$iLam.docx). Hãy lưu file và đóng Word/Excel/PowerPoint/LibreOffice trước khi nộp/thu/chuyển máy.";
        let agent_message = format!("Đã gửi 1 file thực hành về máy giáo viên. {warning}");
        let full = manager
            .record_practical_manifest(
                "MAY01",
                &session_id,
                "t-full",
                2,
                true,
                &manifest,
                &agent_message,
            )
            .unwrap();
        assert!(full.complete, "{}", full.message);
        assert!(full.accepted, "{}", full.message);
        assert_eq!(full.warning, warning);
        assert!(full.message.contains(warning), "{}", full.message);
        assert_eq!(full.delete_manifest.as_deref(), Some(manifest.as_str()));
        assert!(!full.unlock_machine);
        assert!(!full.session_finished);
        manager
            .record_answer("MAY01", &session_id, 1, vec![], true, 0)
            .unwrap();
        assert_eq!(manager.session_state().as_deref(), Some("finished"));
        assert!(manager.machine_fully_collected("MAY01"));

        // Điểm tự động gợi ý 5, giáo viên quyết định 4.
        manager
            .set_practical_score("MAY01", "c1", 4000, "Thiếu trình bày")
            .unwrap();
        let queue = manager.practical_queue_json();
        assert!(queue.contains("\"auto_milli\":5000"), "{queue}");
        assert!(queue.contains("\"manual_milli\":4000"), "{queue}");
        assert!(queue.contains("\"pending\":false"), "{queue}");
        assert!(queue.contains("\"status\":\"passed\""), "{queue}");
        assert!(queue.contains("\"inconclusive_checks\":0"), "{queue}");
        assert!(queue.contains("\"warning\":\"Cảnh báo"), "{queue}");
        let appeal = manager.appeal_html("MAY01").unwrap();
        assert!(appeal.contains("— Đạt —"), "{appeal}");
        assert!(appeal.contains("còn file khóa"), "{appeal}");
        let restored = ExamManager::new(dir.clone());
        let restored_queue = restored.practical_queue_json();
        assert!(
            restored_queue.contains("Thiếu trình bày"),
            "{restored_queue}"
        );
        assert!(
            restored_queue.contains("\"warning\":\"Cảnh báo"),
            "{restored_queue}"
        );
        assert!(restored
            .export_csv()
            .contains("Điểm thực hành giáo viên chấm"));
        // Tải lẻ đúng file của đúng học sinh; đường dẫn thoát/không có
        // trong ca bị chặn, không lộ đường dẫn nội bộ.
        let (filename, downloaded) = manager
            .practical_file_download("MAY01", "BaiLam.txt")
            .unwrap();
        assert_eq!(filename, "HS01_BaiLam.txt");
        assert_eq!(downloaded, data);
        assert!(manager
            .practical_file_download("MAY01", "../BaiLam.txt")
            .is_err());
        assert!(manager
            .practical_file_download("MAY02", "BaiLam.txt")
            .is_err());

        // Mở lại nộp mới xóa điểm chấm tay và đánh giá tự động cũ;
        // chưa thu đủ bản mới thì không chấp nhận điểm tự động.
        manager.reopen("MAY01").unwrap();
        let reopened_queue = manager.practical_queue_json();
        assert!(
            reopened_queue.contains("\"manual_milli\":null"),
            "{reopened_queue}"
        );
        assert!(
            reopened_queue.contains("\"pending\":true"),
            "{reopened_queue}"
        );
        assert!(manager.accept_practical_auto("MAY01").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn answer_autosave_journals_incrementally_and_replays_after_torn_tail() {
        let (manager, dir, session_id) = started_manager("journal");
        let snapshot_before = std::fs::read(dir.join(SESSION_FILE)).unwrap();
        manager
            .record_answer(
                "MAY01",
                &session_id,
                1,
                vec![tok_ans(&manager, "MAY01", "q3", &["B"])],
                false,
                1,
            )
            .unwrap();
        manager
            .record_answer(
                "MAY02",
                &session_id,
                1,
                vec![tok_ans(&manager, "MAY02", "q3", &["A"])],
                false,
                0,
            )
            .unwrap();
        // Tự lưu chỉ ghi tăng dần vào nhật ký, không ghi lại toàn bộ ca.
        assert_eq!(
            std::fs::read(dir.join(SESSION_FILE)).unwrap(),
            snapshot_before,
            "tự lưu không được ghi lại file ca thi đầy đủ"
        );
        let journal = std::fs::read_to_string(dir.join(SESSION_JOURNAL_FILE)).unwrap();
        assert_eq!(journal.lines().count(), 2, "{journal}");
        assert!(!journal.contains("exam_snapshot"), "{journal}");

        // Khởi động lại: phát lại nhật ký giữ bài + vi phạm chuyển cửa sổ.
        let restored = ExamManager::new(dir.clone());
        let status = restored.session_json(&[]);
        assert!(status.contains("\"answered\":1"), "{status}");
        assert!(status.contains("\"focus\":1"), "{status}");
        assert!(status.contains("\"violations_total\":1"), "{status}");

        // Mất điện ghi dở: dòng sai mã kiểm tra + đuôi không xuống dòng
        // bị bỏ qua/cắt bỏ, bài đã xác nhận trước đó vẫn còn và ghi
        // tiếp sau đó vẫn phát lại đúng.
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(dir.join(SESSION_JOURNAL_FILE))
                .unwrap();
            file.write_all(b"answer\t999\tgarbage\nanswer\t1000\tpartial")
                .unwrap();
            file.sync_all().unwrap();
        }
        let restored = ExamManager::new(dir.clone());
        let status = restored.session_json(&[]);
        assert!(status.contains("\"answered\":1"), "{status}");
        let journal = std::fs::read_to_string(dir.join(SESSION_JOURNAL_FILE)).unwrap();
        assert!(!journal.contains("partial"), "{journal}");
        restored
            .record_answer(
                "MAY01",
                &session_id,
                2,
                vec![tok_ans(&restored, "MAY01", "q3", &["B"])],
                true,
                1,
            )
            .unwrap();
        let restored = ExamManager::new(dir.clone());
        let status = restored.session_json(&[]);
        assert!(status.contains("\"submitted\":true"), "{status}");

        // Giáo viên mở lại bài (ghi đầy đủ, nén nhật ký): khôi phục
        // không bị bản ghi nhật ký cũ chốt nộp lại.
        restored.reopen("MAY01").unwrap();
        assert!(
            !dir.join(SESSION_JOURNAL_FILE).exists()
                || std::fs::metadata(dir.join(SESSION_JOURNAL_FILE))
                    .map(|m| m.len() == 0)
                    .unwrap_or(true),
            "ghi đầy đủ phải nén/xóa nhật ký"
        );
        let restored = ExamManager::new(dir.clone());
        let status = restored.session_json(&[]);
        assert!(!status.contains("\"submitted\":true"), "{status}");
        assert!(status.contains("\"answered\":1"), "{status}");

        // Sao lưu toàn bộ nén nhật ký vào bản chụp trước khi đóng gói
        // để gói không thiếu bài chỉ nằm trong nhật ký.
        restored
            .record_answer(
                "MAY02",
                &session_id,
                2,
                vec![tok_ans(&restored, "MAY02", "q3", &["B"])],
                false,
                0,
            )
            .unwrap();
        assert!(dir.join(SESSION_JOURNAL_FILE).exists());
        restored.export_backup_package("").unwrap();
        assert!(
            !dir.join(SESSION_JOURNAL_FILE).exists()
                || std::fs::metadata(dir.join(SESSION_JOURNAL_FILE))
                    .map(|m| m.len() == 0)
                    .unwrap_or(true),
            "sao lưu phải nén nhật ký trước khi đọc file ca"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn practical_incomplete_round_does_not_overwrite_saved_files() {
        let (manager, dir) = temp_manager("practical-incomplete");
        let exam_id = manager
            .save_exam("Kiểm tra hỗn hợp", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        let config = PracticalConfig {
            enabled: true,
            instructions: "Làm BaiLam.txt".into(),
            theory_points_milli: 5000,
            practical_points_milli: 5000,
            allowed_apps: vec!["word".into()],
            lock_internet: true,
            lock_usb: true,
            block_other_apps: true,
            autosave_secs: 60,
            required_files: vec![qlpm_common::practical::RequiredFile {
                relative_path: "BaiLam.txt".into(),
                min_bytes: 1,
            }],
            starter_files: Vec::new(),
            criteria: vec![qlpm_common::practical::PracticalCriterion {
                id: "c1".into(),
                label: "Hoàn thành file".into(),
                max_milli: 5000,
            }],
            checks: Vec::new(),
        };
        let session_id = manager
            .create_session_with_practical(
                &exam_id,
                "7A9",
                15,
                false,
                true,
                vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
                config,
                Vec::new(),
            )
            .unwrap();
        let saved_path = dir
            .join("exam_practical")
            .join(&session_id)
            .join("HS01")
            .join("BaiLam.txt");
        // Gửi các đoạn trong `chunks`, manifest khai `manifest_files`
        // (khai thừa một file không gửi đoạn để mô phỏng lượt hỏng).
        let send = |transfer: &str,
                    kind: u8,
                    agent_complete: bool,
                    chunks: &[(&str, &[u8])],
                    manifest_files: &[(&str, &[u8])],
                    message: &str| {
            for (path, data) in chunks {
                let sha = hex_encode(&qlpm_common::crypto::sha256(data));
                manager
                    .record_practical_chunk(
                        "MAY01",
                        &session_id,
                        transfer,
                        path,
                        0,
                        data.len() as u64,
                        &sha,
                        data,
                    )
                    .unwrap();
            }
            let manifest = manifest_files
                .iter()
                .map(|(path, data)| {
                    format!(
                        "{path}\t{}\t{}",
                        data.len(),
                        hex_encode(&qlpm_common::crypto::sha256(data))
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            manager
                .record_practical_manifest(
                    "MAY01",
                    &session_id,
                    transfer,
                    kind,
                    agent_complete,
                    &manifest,
                    message,
                )
                .unwrap()
        };

        // Tự sao lưu trọn manifest: bản sao lưu đầu tiên vào vị trí chính.
        let v0: &[u8] = "BÀI LÀM bản sao lưu".as_bytes();
        let outcome = send(
            "t-auto-ok",
            1,
            true,
            &[("BaiLam.txt", v0)],
            &[("BaiLam.txt", v0)],
            "đã gửi",
        );
        assert!(outcome.accepted, "{}", outcome.message);
        assert_eq!(std::fs::read(&saved_path).unwrap(), v0);

        // Tự sao lưu hỏng manifest (thiếu đoạn một file): phần nhận
        // dở không ghi đè bản cũ.
        let v_bad: &[u8] = "BÀI LÀM bản hỏng".as_bytes();
        let other: &[u8] = b"file khac";
        let outcome = send(
            "t-auto-bad",
            1,
            false,
            &[("BaiLam.txt", v_bad)],
            &[("BaiLam.txt", v_bad), ("Khac.txt", other)],
            "chưa gửi đủ",
        );
        assert!(!outcome.complete, "{}", outcome.message);
        assert_eq!(
            std::fs::read(&saved_path).unwrap(),
            v0,
            "lượt tự sao lưu hỏng không được ghi đè bản cũ"
        );

        // Thu bài chưa trọn (máy học sinh báo chưa trọn): file mới
        // chỉ nằm ở đĩa tạm rồi bị dọn, bản cũ trên đĩa giữ nguyên,
        // không trả manifest xóa bản học sinh.
        let v2: &[u8] = "BÀI LÀM bản thu dở".as_bytes();
        let outcome = send(
            "t-collect-incomplete",
            3,
            false,
            &[("BaiLam.txt", v2)],
            &[("BaiLam.txt", v2)],
            "file đang bị ứng dụng khóa, chưa thu trọn",
        );
        assert!(!outcome.complete, "{}", outcome.message);
        assert!(outcome.delete_manifest.is_none());
        assert_eq!(
            std::fs::read(&saved_path).unwrap(),
            v0,
            "lượt thu chưa trọn không được ghi đè bản cũ"
        );

        // Thu trọn: file tạm mới được đổi tên nguyên tử vào vị trí
        // chính và chỉ khi đó mới trả manifest xóa.
        let v1: &[u8] = "BÀI LÀM bản thu đủ".as_bytes();
        let outcome = send(
            "t-collect-full",
            3,
            true,
            &[("BaiLam.txt", v1)],
            &[("BaiLam.txt", v1)],
            "đã gửi đủ",
        );
        assert!(outcome.complete, "{}", outcome.message);
        assert!(outcome.delete_manifest.is_some());
        assert_eq!(std::fs::read(&saved_path).unwrap(), v1);

        // Khôi phục từ đĩa: siêu dữ liệu trỏ đúng bản thu đủ.
        let restored = ExamManager::new(dir.clone());
        let payloads = restored.practical_start_payloads(None);
        let restored_file = payloads[0]
            .5
            .iter()
            .find(|f| f.relative_path == "BaiLam.txt")
            .expect("bản thực hành đã thu phải khôi phục được");
        assert_eq!(restored_file.data, v1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bank_meta_clone_search_and_old_exam_compat() {
        let (_manager, dir) = temp_manager("bank-meta");
        // Đề cũ định dạng QLPM-EXAM 1 (đợt 1) vẫn nạp được, chưa có nhãn.
        let old_dir = dir.join("exams");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::write(
            old_dir.join("exam-old.exam"),
            "QLPM-EXAM\t1\nexam\texam-old\tĐề cũ\tTin học\t6\nq\tq1\tmcq\t10000\tThủ đô?\t2\tA\tHuế\tB\tHà Nội\t1\tB\n",
        )
        .unwrap();
        let manager = ExamManager::new(dir.clone());
        assert!(manager.list_exams_json().contains("Đề cũ"));

        let id = manager
            .save_exam_with_meta(
                "Kiểm tra bộ nhớ",
                "Tin học",
                "7",
                "Thông hiểu",
                &["giữa kì".into(), "bộ nhớ".into()],
                "[MCQ] Câu 1: RAM là?\n*A. Bộ nhớ tạm  B. Ổ cứng\n",
                Vec::new(),
            )
            .unwrap();
        let list = manager.list_exams_json();
        assert!(
            list.contains("Thông hiểu") && list.contains("giữa kì"),
            "{list}"
        );
        // Tìm không dấu theo nội dung câu + lọc mức độ/nhãn.
        let found = manager.bank_search_json("bo nho tam", "", "", "", "", "");
        assert!(found.contains(&id), "{found}");
        let filtered = manager.bank_search_json("", "Tin học", "7", "Thông hiểu", "giữa", "mcq");
        assert!(filtered.contains(&id), "{filtered}");
        let none = manager.bank_search_json("", "", "9", "", "", "");
        assert!(!none.contains(&id), "{none}");
        // Nhân bản sang khối/mức độ khác, nguồn gốc rõ ràng.
        let clone_id = manager
            .clone_exam(
                &id,
                "Kiểm tra bộ nhớ khối 8",
                "Tin học",
                "8",
                "Vận dụng",
                &["cuối kì".into()],
            )
            .unwrap();
        assert_ne!(clone_id, id);
        let list = manager.list_exams_json();
        assert!(list.contains("Nhân bản từ"), "{list}");
        assert!(
            list.contains("Vận dụng") && list.contains("cuối kì"),
            "{list}"
        );
        // Nhãn sống qua khởi động lại (file .meta), đề .exam vẫn bản 2.
        let reopened = ExamManager::new(dir.clone());
        assert!(reopened.list_exams_json().contains("cuối kì"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bank_share_package_security_and_draft_import() {
        let (manager, dir) = temp_manager("bank-share");
        let id = manager
            .save_exam_with_meta(
                "Đề chia sẻ",
                "Tin học",
                "7",
                "Nhận biết",
                &["chia sẻ".into()],
                "[MCQ] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n[DIEN] Câu 2: Bộ nhớ chỉ đọc là [[ROM]].\n",
                Vec::new(),
            )
            .unwrap();
        // Kèm đáp án mà không mật khẩu/mật khẩu ngắn: bị chặn.
        assert!(manager
            .export_share_package(&[id.clone()], true, "")
            .is_err());
        assert!(manager
            .export_share_package(&[id.clone()], true, "ngan")
            .is_err());
        let package = manager
            .export_share_package(&[id.clone()], true, "mat-khau-dong-nghiep")
            .unwrap();
        let package_text = String::from_utf8_lossy(&package);
        assert!(
            !package_text.contains("Hà Nội"),
            "đáp án lộ trong gói mã hóa"
        );
        // Máy giáo viên khác: sai mật khẩu, gói bị sửa đều bị từ chối.
        let (other, other_dir) = temp_manager("bank-share-other");
        assert!(other
            .import_package_preview_json(&package, "sai-mat-khau", "Phòng Tin 1")
            .is_err());
        let mut tampered = package.clone();
        let last = tampered.len() - 5;
        tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
        assert!(other
            .import_package_preview_json(&tampered, "mat-khau-dong-nghiep", "Phòng Tin 1")
            .is_err());
        let preview = other
            .import_package_preview_json(&package, "mat-khau-dong-nghiep", "Phòng Tin 1")
            .unwrap();
        assert!(
            preview.contains("Đề chia sẻ") && preview.contains("\"has_answers\":true"),
            "{preview}"
        );
        let message = other
            .import_package(
                &package,
                "mat-khau-dong-nghiep",
                "merge",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert!(message.contains("Đã nhập 1 bộ đề"), "{message}");
        // Nhập lại cùng gói: trùng nên bỏ qua; chọn nhập bản sao thì thêm.
        let message = other
            .import_package(
                &package,
                "mat-khau-dong-nghiep",
                "merge",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert!(message.contains("bỏ qua 1"), "{message}");
        let message = other
            .import_package(
                &package,
                "mat-khau-dong-nghiep",
                "merge",
                true,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert!(message.contains("Đã nhập 1 bộ đề"), "{message}");

        // Gói không kèm đáp án: nhập thành nháp, không phát thi được.
        let draft_package = manager.export_share_package(&[id], false, "").unwrap();
        assert!(!String::from_utf8_lossy(&draft_package).contains("ROM"));
        let (third, third_dir) = temp_manager("bank-share-draft");
        third
            .import_package(&draft_package, "", "merge", false, "Phòng Tin 1", "")
            .unwrap();
        let list = third.list_exams_json();
        assert!(list.contains("chưa có đáp án"), "{list}");
        let draft_id = third.lock().exams[0].id.clone();
        let err = third
            .create_session(
                &draft_id,
                "7A9",
                15,
                false,
                true,
                vec![("HS01".into(), "A".into(), "MAY01".into())],
            )
            .unwrap_err();
        assert!(err.contains("chưa phát thi được"), "{err}");
        // Đưa vào ô soạn không lộ đáp án.
        let text_json = third.bank_exam_text_json(&draft_id, false).unwrap();
        assert!(!text_json.contains("ROM"), "{text_json}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other_dir);
        let _ = std::fs::remove_dir_all(&third_dir);
    }

    #[test]
    fn bank_backup_restore_replace_and_merge_session() {
        let (manager, dir, session_id) = started_manager("bank-backup");
        manager
            .record_answer(
                "MAY01",
                &session_id,
                10,
                vec![tok_ans(&manager, "MAY01", "q3", &["B"])],
                true,
                0,
            )
            .unwrap();
        let backup = manager.export_backup_package("mat-khau-sao-luu").unwrap();
        // Máy mới khôi phục thay thế: có đề, ca thi, bảng điểm.
        let (restored, restored_dir) = temp_manager("bank-restore");
        let preview = restored
            .import_package_preview_json(&backup, "mat-khau-sao-luu", "Phòng Tin 1")
            .unwrap();
        assert!(preview.contains("\"kind\":\"backup\""), "{preview}");
        assert!(preview.contains("\"has_session\":true"), "{preview}");
        assert!(preview.contains("\"has_scoreboard\":true"), "{preview}");
        let message = restored
            .import_package(
                &backup,
                "mat-khau-sao-luu",
                "replace",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert!(message.contains("Đã khôi phục toàn bộ"), "{message}");
        assert!(restored.list_exams_json().contains("Kiểm tra đợt 2"));
        assert!(restored.export_csv().contains("Nguyễn Văn A"));
        // Gói chia sẻ không được khôi phục thay thế.
        let exam_id = restored.lock().exams[0].id.clone();
        let share = restored
            .export_share_package(&[exam_id], true, "mat-khau-chia-se")
            .unwrap();
        assert!(restored
            .import_package(
                &share,
                "mat-khau-chia-se",
                "replace",
                false,
                "Phòng Tin 1",
                ""
            )
            .is_err());
        // Đang có ca chưa kết thúc: khôi phục ca bị chặn, nhập đề vẫn được.
        assert!(restored
            .import_package(
                &backup,
                "mat-khau-sao-luu",
                "merge",
                false,
                "Phòng Tin 1",
                ""
            )
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&restored_dir);
    }

    #[test]
    fn bank_import_session_room_missing_foreign_merge_and_replace() {
        // Ca thiếu phòng (gói cũ): xem trước báo rõ, nhập gắn ngay
        // phòng hiện tại ở cả hợp nhất lẫn thay thế.
        let (legacy, legacy_dir, _sid) = started_manager("bank-room-legacy");
        assert_eq!(legacy.session_room_name().as_deref(), Some(""));
        let legacy_backup = legacy.export_backup_package("mat-khau-sao-luu").unwrap();
        let (merged, merged_dir) = temp_manager("bank-room-legacy-merge");
        let preview = merged
            .import_package_preview_json(&legacy_backup, "mat-khau-sao-luu", "Phòng Tin 1")
            .unwrap();
        assert!(
            preview.contains(r#""session_room_status":"missing""#),
            "{preview}"
        );
        assert!(preview.contains("chưa có phòng"), "{preview}");
        assert!(
            preview.contains(r#""requires_session_room_choice":false"#),
            "{preview}"
        );
        let message = merged
            .import_package(
                &legacy_backup,
                "mat-khau-sao-luu",
                "merge",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert!(message.contains("đã gắn vào phòng hiện tại"), "{message}");
        assert_eq!(merged.session_room_name().as_deref(), Some("Phòng Tin 1"));
        assert_eq!(
            ExamManager::new(merged_dir.clone())
                .session_room_name()
                .as_deref(),
            Some("Phòng Tin 1"),
            "phòng đã gắn phải sống qua khởi động lại"
        );
        let (replaced, replaced_dir) = temp_manager("bank-room-legacy-replace");
        replaced
            .import_package(
                &legacy_backup,
                "mat-khau-sao-luu",
                "replace",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap();
        assert_eq!(replaced.session_room_name().as_deref(), Some("Phòng Tin 1"));

        // Ca thuộc phòng khác: xem trước cảnh báo + bắt chọn; chưa
        // chọn thì từ chối trước khi ghi bất cứ thứ gì.
        let (source, source_dir) = temp_manager("bank-room-foreign-source");
        let exam_id = source
            .save_exam("Đề phòng khác", "Tin học", "7", EXAM2_TEXT, Vec::new())
            .unwrap();
        source
            .create_session_with_practical_in_room(
                "Phòng Tin 2",
                &exam_id,
                "7A9",
                15,
                true,
                true,
                vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
                PracticalConfig::default(),
                Vec::new(),
            )
            .unwrap();
        let foreign_backup = source.export_backup_package("mat-khau-sao-luu").unwrap();

        let (keep, keep_dir) = temp_manager("bank-room-foreign-keep");
        let preview = keep
            .import_package_preview_json(&foreign_backup, "mat-khau-sao-luu", "Phòng Tin 1")
            .unwrap();
        assert!(
            preview.contains(r#""session_room_status":"foreign""#),
            "{preview}"
        );
        assert!(
            preview.contains(r#""session_room_name":"Phòng Tin 2""#),
            "{preview}"
        );
        assert!(
            preview.contains(r#""current_room_name":"Phòng Tin 1""#),
            "{preview}"
        );
        assert!(
            preview.contains(r#""requires_session_room_choice":true"#),
            "{preview}"
        );
        assert!(preview.contains("không tự đổi phòng"), "{preview}");
        let err = keep
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "merge",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap_err();
        assert!(
            err.contains("chọn gắn ca vào phòng hiện tại hoặc giữ nguyên"),
            "{err}"
        );
        assert_eq!(
            keep.session_room_name(),
            None,
            "chưa chọn thì không được ghi ca"
        );
        assert!(
            !keep.list_exams_json().contains("Đề phòng khác"),
            "chưa chọn thì không được nhập đề"
        );
        let message = keep
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "merge",
                false,
                "Phòng Tin 1",
                "keep",
            )
            .unwrap();
        assert!(
            message.contains("giữ nguyên ca thi thuộc phòng"),
            "{message}"
        );
        assert_eq!(keep.session_room_name().as_deref(), Some("Phòng Tin 2"));

        // Chọn gắn phòng hiện tại: hợp nhất và thay thế đều đổi đúng
        // phòng của ca, giữ nguyên bài/danh sách lớp.
        let (bind_merge, bind_merge_dir) = temp_manager("bank-room-foreign-bind-merge");
        bind_merge
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "merge",
                false,
                "Phòng Tin 1",
                "current",
            )
            .unwrap();
        assert_eq!(
            bind_merge.session_room_name().as_deref(),
            Some("Phòng Tin 1")
        );
        assert!(bind_merge.export_csv().contains("Nguyễn Văn A"));
        let (bind_replace, bind_replace_dir) = temp_manager("bank-room-foreign-bind-replace");
        let err = bind_replace
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "replace",
                false,
                "Phòng Tin 1",
                "",
            )
            .unwrap_err();
        assert!(err.contains("không tự đổi phòng"), "{err}");
        assert_eq!(bind_replace.session_room_name(), None);
        let message = bind_replace
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "replace",
                false,
                "Phòng Tin 1",
                "current",
            )
            .unwrap();
        assert!(message.contains("Đã gắn ca thi từ phòng"), "{message}");
        assert_eq!(
            bind_replace.session_room_name().as_deref(),
            Some("Phòng Tin 1")
        );
        let (keep_replace, keep_replace_dir) = temp_manager("bank-room-foreign-keep-replace");
        keep_replace
            .import_package(
                &foreign_backup,
                "mat-khau-sao-luu",
                "replace",
                false,
                "Phòng Tin 1",
                "keep",
            )
            .unwrap();
        assert_eq!(
            keep_replace.session_room_name().as_deref(),
            Some("Phòng Tin 2")
        );

        for dir in [
            legacy_dir,
            merged_dir,
            replaced_dir,
            source_dir,
            keep_dir,
            bind_merge_dir,
            bind_replace_dir,
            keep_replace_dir,
        ] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn grading_sheet_zip_import_preview_apply_absent_and_wrong_class() {
        let (manager, dir) = temp_manager("grading-import");
        let text = "[MCQ|diem=6] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n\
                    [TL|diem=4] Câu 2: Trình bày vai trò hệ điều hành.\n\
                    Gợi ý: Quản lí phần cứng và chạy chương trình.\n";
        let exam_id = manager
            .save_exam("Kiểm tra phiếu chấm", "Tin học", "7", text, Vec::new())
            .unwrap();
        let session_id = manager
            .create_session_with_attendance_in_room(
                "Phòng 1",
                &exam_id,
                "7A9",
                15,
                true,
                false,
                vec![
                    (
                        "HS01".into(),
                        "Nguyễn Văn A".into(),
                        "MAY01".into(),
                        "present".into(),
                    ),
                    (
                        "HS02".into(),
                        "Trần Thị B".into(),
                        "".into(),
                        "absent".into(),
                    ),
                ],
                PracticalConfig::default(),
                Vec::new(),
                false,
            )
            .unwrap();
        manager
            .record_answer(
                "MAY01",
                &session_id,
                1,
                vec![
                    tok_ans(&manager, "MAY01", "q1", &["B"]),
                    Answer {
                        qid: "q2".into(),
                        values: vec![],
                        text: "Hệ điều hành quản lí máy tính.".into(),
                    },
                ],
                true,
                0,
            )
            .unwrap();

        // Hàng đợi chấm trên app có hướng dẫn chấm + số câu để lọc theo câu.
        let queue = manager.essay_queue_json();
        assert!(queue.contains("Quản lí phần cứng"), "{queue}");
        assert!(queue.contains("\"question_index\":2"), "{queue}");

        // Phiếu chấm: đúng dấu hiệu, bài làm, hướng dẫn, dòng vắng giữ nguyên.
        let sheet = manager.grading_sheet_xlsx().unwrap();
        let rows = qlpm_common::practical::read_xlsx_first_sheet_rows(&sheet).unwrap();
        assert_eq!(rows[0][0], GRADING_SHEET_MARKER);
        assert_eq!(rows[0][1], session_id);
        assert!(rows.iter().any(|r| r
            .get(8)
            .map(|s| s.contains("quản lí máy tính"))
            .unwrap_or(false)));
        assert!(rows
            .iter()
            .any(|r| r.get(3).map(|s| s == "Vắng").unwrap_or(false)));

        // Gói ZIP có phiếu chấm + thư mục từng học sinh.
        let zip = manager.submissions_zip().unwrap();
        let zip_text = String::from_utf8_lossy(&zip);
        assert!(zip_text.contains("Phieu_Cham.xlsx"));
        assert!(zip_text.contains("01_HS01_Nguyễn Văn A/BaiTuLuan.txt"));
        assert!(zip_text.contains("02_HS02_Trần Thị B/TongHop.txt"));

        // Giáo viên chấm offline 3,5/4 rồi tải lên: xem trước 6 + 3,5 = 9,50.
        let mut graded = rows.clone();
        for row in graded.iter_mut().skip(2) {
            if row.get(1).map(|s| s.as_str()) == Some("HS01")
                && row.get(5).map(|s| s.as_str()) == Some("Tự luận")
            {
                while row.len() < 13 {
                    row.push(String::new());
                }
                row[11] = "3,5".into();
                row[12] = "Đủ ý chính".into();
            }
        }
        let graded_xlsx = build_xlsx_generic(
            "Phieu cham",
            &graded
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|c| {
                            if c.parse::<f64>().is_ok() {
                                XlsxCell::Num(c.replace(',', "."))
                            } else {
                                XlsxCell::Text(c.clone())
                            }
                        })
                        .collect()
                })
                .collect::<Vec<_>>(),
        );
        let preview = manager.preview_grading_import_json(&graded_xlsx).unwrap();
        assert!(preview.contains("\"changed\":1"), "{preview}");
        assert!(preview.contains("9.50"), "{preview}");
        // Chưa áp dụng thì điểm chưa đổi.
        assert!(manager.export_csv().contains("Chờ chấm 1 câu tự luận"));
        let applied = manager
            .apply_grading_import_json(&graded_xlsx, false)
            .unwrap();
        assert!(applied.contains("\"count\":1"), "{applied}");
        let csv = manager.export_csv();
        assert!(csv.contains("9.50"), "{csv}");
        assert!(csv.contains("Vắng"), "{csv}");

        // Gói phúc khảo cả lớp: mục lục, phổ điểm, bảng điểm và phiếu
        // từng học sinh đúng thứ tự; vắng vẫn có phiếu trạng thái.
        let appeal_zip = manager.appeal_all_zip().unwrap();
        let appeal_text = String::from_utf8_lossy(&appeal_zip);
        assert!(appeal_text.contains("00_MucLucPhucKhao.html"));
        assert!(appeal_text.contains("01_PhoDiem.txt"));
        assert!(appeal_text.contains("Giỏi (>=8,0): 1"));
        assert!(appeal_text.contains("Điểm trung bình (chỉ bài đã có điểm): 9.50"));
        assert!(appeal_text.contains("02_BangDiemTongHop.xlsx"));
        assert!(appeal_text.contains("03_BangDiemTongHop.csv"));
        assert!(appeal_text.contains("01_HS01_Nguyễn Văn A/PhieuPhucKhao.html"));
        assert!(appeal_text.contains("02_HS02_Trần Thị B/PhieuPhucKhao.html"));
        assert!(appeal_text.contains("Học sinh vắng/miễn thi"));

        // Vượt điểm tối đa: chặn toàn phiếu, điểm cũ giữ nguyên.
        let mut over = graded.clone();
        for row in over.iter_mut().skip(2) {
            if row.get(1).map(|s| s.as_str()) == Some("HS01")
                && row.get(5).map(|s| s.as_str()) == Some("Tự luận")
            {
                row[11] = "4.5".into();
            }
        }
        let over_xlsx = build_xlsx_generic(
            "Phieu cham",
            &over
                .iter()
                .map(|row| row.iter().map(|c| XlsxCell::Text(c.clone())).collect())
                .collect::<Vec<_>>(),
        );
        assert!(manager
            .apply_grading_import_json(&over_xlsx, false)
            .unwrap_err()
            .contains("vượt điểm tối đa"));
        assert!(manager.export_csv().contains("9.50"));

        // Phiếu của ca/lớp khác: chặn tải nhầm.
        let mut wrong = graded.clone();
        wrong[0][1] = "ca-khac".into();
        wrong[0][2] = "7A1".into();
        let wrong_xlsx = build_xlsx_generic(
            "Phieu cham",
            &wrong
                .iter()
                .map(|row| row.iter().map(|c| XlsxCell::Text(c.clone())).collect())
                .collect::<Vec<_>>(),
        );
        assert!(manager
            .preview_grading_import_json(&wrong_xlsx)
            .unwrap_err()
            .contains("ca/lớp khác"));

        // Để trống = giữ nguyên; "-" = xóa điểm nhưng phải xác nhận riêng.
        let mut keep = graded.clone();
        for row in keep.iter_mut().skip(2) {
            if row.get(1).map(|s| s.as_str()) == Some("HS01")
                && row.get(5).map(|s| s.as_str()) == Some("Tự luận")
            {
                row[11] = String::new();
                row[12] = "Nhận xét này không ghi đè khi giữ điểm".into();
            }
        }
        let keep_xlsx = build_xlsx_generic(
            "Phieu cham",
            &keep
                .iter()
                .map(|row| row.iter().map(|c| XlsxCell::Text(c.clone())).collect())
                .collect::<Vec<_>>(),
        );
        let keep_preview = manager.preview_grading_import_json(&keep_xlsx).unwrap();
        assert!(keep_preview.contains("\"keep_count\":1"), "{keep_preview}");
        assert!(
            keep_preview.contains("\"action\":\"keep\""),
            "{keep_preview}"
        );
        manager
            .apply_grading_import_json(&keep_xlsx, false)
            .unwrap();
        assert!(manager.export_csv().contains("9.50"));

        let mut clear = graded.clone();
        for row in clear.iter_mut().skip(2) {
            if row.get(1).map(|s| s.as_str()) == Some("HS01")
                && row.get(5).map(|s| s.as_str()) == Some("Tự luận")
            {
                row[11] = "-".into();
                row[12] = "Chấm nhầm, xóa để chấm lại".into();
            }
        }
        let clear_xlsx = build_xlsx_generic(
            "Phieu cham",
            &clear
                .iter()
                .map(|row| row.iter().map(|c| XlsxCell::Text(c.clone())).collect())
                .collect::<Vec<_>>(),
        );
        let clear_preview = manager.preview_grading_import_json(&clear_xlsx).unwrap();
        assert!(
            clear_preview.contains("\"clear_count\":1"),
            "{clear_preview}"
        );
        assert!(
            clear_preview.contains("\"action\":\"clear\""),
            "{clear_preview}"
        );
        assert!(manager
            .apply_grading_import_json(&clear_xlsx, false)
            .unwrap_err()
            .contains("xác nhận xóa điểm"));
        assert!(manager.export_csv().contains("9.50"));
        let cleared = manager
            .apply_grading_import_json(&clear_xlsx, true)
            .unwrap();
        assert!(cleared.contains("\"clear_count\":1"), "{cleared}");
        assert!(manager.export_csv().contains("Chờ chấm 1 câu tự luận"));
        // Chấm lại để các kiểm tra hàng loạt phía dưới giữ nguyên kỳ vọng.
        manager
            .apply_grading_import_json(&graded_xlsx, false)
            .unwrap();
        assert!(manager.export_csv().contains("9.50"));

        // Chấm hàng loạt trên app: sai một dòng không lưu dòng nào.
        assert!(manager
            .set_essay_scores_bulk(&[("MAY01".into(), "q2".into(), 9999, "".into())])
            .is_err());
        assert!(manager.export_csv().contains("9.50"));
        manager
            .set_essay_scores_bulk(&[("MAY01".into(), "q2".into(), 4000, "Trọn vẹn".into())])
            .unwrap();
        assert!(manager.export_csv().contains("10.00"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bank_usage_history_and_quality_warnings() {
        // Hàm cảnh báo thuần: quá dễ, quá khó, dấu hiệu đáp án sai, mẫu nhỏ.
        let easy = usage_warnings(
            20,
            19,
            1,
            0,
            97.0,
            &[("A".into(), 19, true), ("B".into(), 1, false)],
            Some(5),
        );
        assert!(easy.iter().any(|w| w.code == "too_easy"), "{easy:?}");
        let hard = usage_warnings(
            20,
            1,
            19,
            0,
            10.0,
            &[("A".into(), 1, true), ("B".into(), 19, false)],
            Some(-20),
        );
        assert!(hard.iter().any(|w| w.code == "too_hard"), "{hard:?}");
        assert!(
            hard.iter().any(|w| w.code == "suspected_wrong_key"),
            "{hard:?}"
        );
        assert!(
            hard.iter().any(|w| w.code == "negative_discrimination"),
            "{hard:?}"
        );
        let small = usage_warnings(5, 5, 0, 0, 100.0, &[], None);
        assert!(small.iter().all(|w| w.level == "info"), "{small:?}");

        // Lịch sử thật: phát đề, học sinh làm, kết thúc, xem lịch sử.
        let (manager, dir) = temp_manager("bank-history");
        let exam_id = manager
            .save_exam(
                "Đề lịch sử",
                "Tin học",
                "7",
                "[MCQ] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
                Vec::new(),
            )
            .unwrap();
        let roster: Vec<(String, String, String)> = (1..=12)
            .map(|i| {
                (
                    format!("HS{i:02}"),
                    format!("Học sinh {i}"),
                    format!("MAY{i:02}"),
                )
            })
            .collect();
        let session_id = manager
            .create_session(&exam_id, "7A9", 15, true, true, roster)
            .unwrap();
        for i in 1..=12 {
            manager
                .record_answer(
                    &format!("MAY{i:02}"),
                    &session_id,
                    10,
                    vec![tok_ans(&manager, &format!("MAY{i:02}"), "q1", &["B"])],
                    true,
                    0,
                )
                .unwrap();
        }
        manager.finish(false).unwrap();
        let history = manager.bank_history_json(&exam_id);
        assert!(history.contains("\"uses\":1"), "{history}");
        assert!(history.contains("too_easy"), "{history}");
        assert!(history.contains("7A9"), "{history}");
        // Lịch sử sống qua khởi động lại.
        let reopened = ExamManager::new(dir.clone());
        assert!(reopened.bank_history_json(&exam_id).contains("\"uses\":1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_room_isolation_same_machine_id_two_rooms() {
        let (manager, dir) = temp_manager("room-isolation");
        let exam_id = manager
            .save_exam(
                "Đề cách ly phòng",
                "Tin học",
                "7",
                "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
                Vec::new(),
            )
            .unwrap();
        manager
            .create_session_with_practical_in_room(
                "Phòng Tin 1",
                &exam_id,
                "7A9",
                15,
                true,
                true,
                vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
                PracticalConfig::default(),
                Vec::new(),
            )
            .unwrap();
        assert_eq!(manager.session_room_name().as_deref(), Some("Phòng Tin 1"));
        assert!(manager.has_unfinished_session());
        assert!(manager.session_matches_room("Phòng Tin 1"));
        assert!(!manager.session_matches_room("Phòng Tin 2"));
        // Máy MAY01 ở phòng 2 không nhận đề/lệnh điều khiển của ca phòng 1.
        assert_eq!(
            manager.start_payloads_for_room(Some("Phòng Tin 1")).len(),
            1
        );
        assert!(manager
            .start_payloads_for_room(Some("Phòng Tin 2"))
            .is_empty());
        assert!(manager
            .start_payload_for_in_room(Some("Phòng Tin 2"), "MAY01")
            .is_none());
        assert_eq!(
            manager.control_targets_for_room(Some("Phòng Tin 1")).len(),
            1
        );
        assert!(manager
            .control_targets_for_room(Some("Phòng Tin 2"))
            .is_empty());
        assert!(manager
            .practical_start_payloads_for_room(Some("Phòng Tin 2"), None)
            .is_empty());
        // Phòng của ca sống qua khôi phục từ đĩa.
        let restored = ExamManager::new(dir.clone());
        assert_eq!(restored.session_room_name().as_deref(), Some("Phòng Tin 1"));
        assert!(restored
            .start_payloads_for_room(Some("Phòng Tin 2"))
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_session_without_room_binds_to_current_room() {
        let (manager, dir, _session_id) = started_manager("legacy-room");
        // Giả lập file ca cũ: bỏ hai cột cuối (phòng + cờ chờ phát)
        // khỏi dòng session rồi khôi phục.
        let path = dir.join(SESSION_FILE);
        let text = std::fs::read_to_string(&path).unwrap();
        let legacy: Vec<String> = text
            .lines()
            .map(|line| {
                if line.starts_with("session\t") {
                    let fields: Vec<&str> = line.split('\t').collect();
                    fields[..fields.len() - 2].join("\t")
                } else {
                    line.to_string()
                }
            })
            .collect();
        std::fs::write(&path, legacy.join("\n") + "\n").unwrap();
        drop(manager);
        let restored = ExamManager::new(dir.clone());
        assert_eq!(restored.session_room_name().as_deref(), Some(""));
        // Rỗng = phòng hiện tại khi khôi phục: gán rồi lưu lại, sau đó
        // ca chỉ thuộc đúng phòng đó.
        assert!(restored.bind_legacy_session_room("Phòng Tin 1"));
        assert!(!restored.bind_legacy_session_room("Phòng Tin 2"));
        assert_eq!(restored.session_room_name().as_deref(), Some("Phòng Tin 1"));
        assert!(restored
            .start_payloads_for_room(Some("Phòng Tin 2"))
            .is_empty());
        let reopened = ExamManager::new(dir.clone());
        assert_eq!(reopened.session_room_name().as_deref(), Some("Phòng Tin 1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expire_broadcast_pending_survives_submit_at_expiry_second() {
        let (manager, dir, session_id) = started_manager("expire-pending");
        // Hết giờ ngay: MAY01 nộp đúng giây hết giờ, đường nộp bài là
        // nơi kích hoạt chuyển trạng thái (không ai phát lệnh thu).
        manager.set_session_ends_unix_for_test(now_unix() - 1);
        let (ok, code) = manager
            .record_answer(
                "MAY01",
                &session_id,
                10,
                vec![tok_ans(&manager, "MAY01", "q3", &["B"])],
                true,
                0,
            )
            .unwrap();
        assert!(ok && code == "submitted");
        assert_eq!(manager.session_state().as_deref(), Some("expired"));
        // Cờ chờ phát còn đó cho luồng nền, máy còn lại vẫn trong
        // danh sách thu, máy đã nộp không bị thu lại.
        assert!(manager.expire_broadcast_pending());
        let targets = manager.expire_collect_targets("");
        assert_eq!(targets.len(), 1, "{targets:?}");
        assert_eq!(targets[0].0, "MAY02");
        assert!(targets[0].2, "thu lý thuyết MAY02");
        // Claim đúng một luồng; phát lỗi giữ cờ để thử lại, phát
        // thành công xóa cờ và không claim lại được (không phát trùng).
        assert!(manager.claim_expire_broadcast());
        assert!(!manager.claim_expire_broadcast());
        manager.finish_expire_broadcast(false);
        assert!(manager.expire_broadcast_pending());
        assert!(manager.claim_expire_broadcast());
        manager.finish_expire_broadcast(true);
        assert!(!manager.expire_broadcast_pending());
        assert!(!manager.claim_expire_broadcast());
        // Cờ đã xóa bền vững qua khôi phục.
        let restored = ExamManager::new(dir.clone());
        assert!(!restored.expire_broadcast_pending());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expire_pending_restored_after_restart_and_cleared_by_extend() {
        let (manager, dir, _session_id) = started_manager("expire-restart");
        manager.set_session_ends_unix_for_test(now_unix() - 1);
        // Không poll trạng thái, không nộp bài: chỉ cần một đường đọc
        // bất kỳ chạm mốc hết giờ là cờ chờ phát được đặt và lưu đĩa.
        assert!(manager.expire_if_needed());
        assert!(manager.expire_broadcast_pending());
        drop(manager);
        // Khởi động lại máy giáo viên sau hết giờ: cờ vẫn chờ phát để
        // luồng nền thu bài, không chờ giáo viên mở panel.
        let restored = ExamManager::new(dir.clone());
        assert_eq!(restored.session_state().as_deref(), Some("expired"));
        assert!(restored.expire_broadcast_pending());
        assert_eq!(restored.expire_collect_targets("").len(), 2);
        // Gia hạn mở lại ca thì đợt thu hết giờ không còn cần phát.
        restored.extend(5).unwrap();
        assert_eq!(restored.session_state().as_deref(), Some("running"));
        assert!(!restored.expire_broadcast_pending());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
