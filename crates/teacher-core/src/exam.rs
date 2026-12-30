//! Kiểm tra trên phòng máy (đợt 1) — phía máy giáo viên.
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
use qlpm_common::crypto::{hex_encode, random_bytes};
use qlpm_common::exam::{
    decode_answers, deserialize_exam, encode_answers, grade, parse_exam_text, serialize_exam,
    student_payload_json, validate_exam, Answer, Exam, Kind,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const SESSION_FILE: &str = "exam_session.txt";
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
    std::fs::write(&tmp, content).map_err(|e| format!("Không ghi được {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Không lưu được {}: {e}", path.display())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionState {
    Running,
    /// Hết giờ: không nhận sửa bài nữa, nhưng vẫn nhận gói niêm phong cuối
    /// (submitted=true) để không mất bài khi mạng chậm.
    Expired,
    /// Giáo viên bấm kết thúc ca.
    Finished,
}

impl SessionState {
    fn as_str(self) -> &'static str {
        match self {
            SessionState::Running => "running",
            SessionState::Expired => "expired",
            SessionState::Finished => "finished",
        }
    }
    fn parse(s: &str) -> SessionState {
        match s {
            "expired" => SessionState::Expired,
            "finished" => SessionState::Finished,
            _ => SessionState::Running,
        }
    }
}

#[derive(Debug, Clone)]
struct StudentState {
    student_id: String,
    name: String,
    machine_id: String,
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
}

impl StudentState {
    fn answered_count(&self) -> usize {
        self.answers
            .iter()
            .filter(|a| a.values.iter().any(|v| !v.trim().is_empty()) || !a.text.trim().is_empty())
            .count()
    }
    fn essay_milli(&self) -> i64 {
        self.essay_scores.iter().map(|(_, p, _)| *p).sum()
    }
    fn essay_score(&self, qid: &str) -> Option<(i64, &str)> {
        self.essay_scores
            .iter()
            .find(|(q, _, _)| q == qid)
            .map(|(_, p, c)| (*p, c.as_str()))
    }
}

#[derive(Debug, Clone)]
struct Session {
    id: String,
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
    /// Danh sách lớp đã khóa lúc phát đề, đúng thứ tự giáo viên nhập.
    roster: Vec<StudentState>,
}

impl Session {
    fn remaining_secs(&self, now: i64) -> i64 {
        (self.ends_unix - now).max(0)
    }
    fn student_mut(&mut self, machine_id: &str) -> Option<&mut StudentState> {
        self.roster.iter_mut().find(|s| s.machine_id == machine_id)
    }
    fn student(&self, machine_id: &str) -> Option<&StudentState> {
        self.roster.iter().find(|s| s.machine_id == machine_id)
    }
}

/// Điểm của một học sinh tại thời điểm hiện tại.
struct StudentGrade {
    auto_milli: i64,
    essay_milli: i64,
    total_milli: i64,
    max_milli: i64,
    pending_qids: Vec<String>,
}

fn grade_student(session: &Session, student: &StudentState) -> StudentGrade {
    let g = grade(&session.exam, &student.answers);
    // Câu tự luận đã chấm xong thì không còn "chờ chấm".
    // per_question: cờ None = tự luận có bài làm đang chờ chấm tay.
    let pending: Vec<String> = g
        .per_question
        .iter()
        .filter(|(_, _, _, full)| full.is_none())
        .map(|(qid, _, _, _)| qid.clone())
        .filter(|qid| student.essay_score(qid).is_none())
        .collect();
    let essay = student.essay_milli();
    StudentGrade {
        auto_milli: g.auto_milli,
        essay_milli: essay,
        total_milli: (g.auto_milli + essay).min(g.max_milli),
        max_milli: g.max_milli,
        pending_qids: pending,
    }
}

struct Inner {
    data_dir: PathBuf,
    exams: Vec<Exam>,
    session: Option<Session>,
}

/// Bộ quản lý kiểm tra phía giáo viên. Mọi method tự khóa Mutex nội bộ;
/// bọc `Arc<ExamManager>` để chia sẻ giữa http_api và lan_server.
pub struct ExamManager {
    inner: Mutex<Inner>,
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
        ExamManager {
            inner: Mutex::new(Inner {
                data_dir,
                exams,
                session,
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
                format!(
                    "{{\"id\":{},\"title\":{},\"subject\":{},\"grade\":{},\
                     \"question_count\":{},\"essay_count\":{},\"total_milli\":{}}}",
                    jstr(&exam.id),
                    jstr(&exam.title),
                    jstr(&exam.subject),
                    jstr(&exam.grade),
                    exam.questions.len(),
                    essay,
                    total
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
    ) -> String {
        match parse_exam_text("preview", title, subject, grade_level, text) {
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
                format!(
                    "{{\"ok\":{},\"errors\":[{}],\"questions\":[{}]}}",
                    errors.is_empty(),
                    errors.iter().map(|e| jstr(e)).collect::<Vec<_>>().join(","),
                    questions.join(",")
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
    ) -> Result<String, String> {
        let exam = parse_exam_text(&new_id("exam"), title, subject, grade_level, text)
            .map_err(|errors| errors.join("\n"))?;
        let errors = validate_exam(&exam);
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let mut inner = self.lock();
        let path = inner
            .data_dir
            .join(EXAMS_DIR)
            .join(format!("{}.exam", exam.id));
        atomic_write(&path, serialize_exam(&exam).as_bytes())?;
        let id = exam.id.clone();
        inner.exams.push(exam);
        Ok(id)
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
        for (student_id, name, machine_id) in &roster {
            if student_id.trim().is_empty() || name.trim().is_empty() {
                return Err("Danh sách lớp có dòng thiếu mã hoặc họ tên học sinh.".to_string());
            }
            if machine_id.trim().is_empty() {
                return Err(format!(
                    "Học sinh {name} chưa được gán máy. Thầy gán máy hoặc bỏ dòng này khỏi danh sách."
                ));
            }
            if !seen_machines.insert(machine_id.clone()) {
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
        let mut inner = self.lock();
        if let Some(session) = &inner.session {
            if session.state != SessionState::Finished {
                return Err(
                    "Đang có một ca kiểm tra chưa kết thúc. Thầy kết thúc ca hiện tại trước khi phát ca mới."
                        .to_string(),
                );
            }
        }
        let exam = inner
            .exams
            .iter()
            .find(|e| e.id == exam_id)
            .cloned()
            .ok_or_else(|| {
                "Không tìm thấy bộ đề đã chọn. Thầy tải lại danh sách đề.".to_string()
            })?;
        let now = now_unix();
        let session = Session {
            id: new_id("session"),
            exam,
            class_name: class_name.trim().to_string(),
            duration_mins,
            started_unix: now,
            ends_unix: now + duration_mins as i64 * 60,
            show_score,
            lock_internet,
            state: SessionState::Running,
            roster: roster
                .into_iter()
                .map(|(student_id, name, machine_id)| StudentState {
                    student_id,
                    name,
                    machine_id,
                    seed: random_seed(),
                    seq: 0,
                    answers: Vec::new(),
                    submitted: false,
                    submitted_unix: None,
                    focus: 0,
                    last_seen_unix: None,
                    collect_requested: false,
                    essay_scores: Vec::new(),
                })
                .collect(),
        };
        persist_session(&inner.data_dir, Some(&session))?;
        let id = session.id.clone();
        inner.session = Some(session);
        Ok(id)
    }

    /// Trạng thái ca thi cho giao diện giáo viên. `stations` là
    /// `(machine_id, online, exam_cap, version)` do lan_server cấp để tính
    /// sẵn sàng từng học sinh. Chưa có ca: `{"ok":true,"session":null}`.
    pub fn session_json(&self, stations: &[(String, bool, bool, String)]) -> String {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return "{\"ok\":true,\"session\":null}".to_string();
        };
        let now = now_unix();
        let mut ready = 0usize;
        let mut submitted = 0usize;
        let mut pending_total = 0usize;
        let students: Vec<String> = session
            .roster
            .iter()
            .map(|student| {
                let station = stations
                    .iter()
                    .find(|(m, _, _, _)| m == &student.machine_id);
                let (online, exam_cap, version) = match station {
                    Some((_, online, cap, version)) => (*online, *cap, version.as_str()),
                    None => (false, false, ""),
                };
                let is_ready = online && exam_cap;
                if is_ready {
                    ready += 1;
                }
                if student.submitted {
                    submitted += 1;
                }
                let g = grade_student(session, student);
                pending_total += g.pending_qids.len();
                let readiness = if student.submitted {
                    "submitted"
                } else if !online {
                    "offline"
                } else if !exam_cap {
                    "unsupported"
                } else {
                    "ready"
                };
                format!(
                    "{{\"student_id\":{},\"name\":{},\"machine_id\":{},\
                     \"online\":{},\"exam_cap\":{},\"version\":{},\"ready\":{},\
                     \"readiness\":{},\"seq\":{},\"answered\":{},\
                     \"total_questions\":{},\"submitted\":{},\"submitted_unix\":{},\
                     \"focus\":{},\"last_seen_unix\":{},\"collect_requested\":{},\
                     \"auto_milli\":{},\"essay_milli\":{},\"total_milli\":{},\
                     \"max_milli\":{},\"pending_essay\":{},\"score10\":{:.2}}}",
                    jstr(&student.student_id),
                    jstr(&student.name),
                    jstr(&student.machine_id),
                    online,
                    exam_cap,
                    jstr(version),
                    is_ready,
                    jstr(readiness),
                    student.seq,
                    student.answered_count(),
                    session.exam.questions.len(),
                    student.submitted,
                    jopt_i64(student.submitted_unix),
                    student.focus,
                    jopt_i64(student.last_seen_unix),
                    student.collect_requested,
                    g.auto_milli,
                    g.essay_milli,
                    g.total_milli,
                    g.max_milli,
                    g.pending_qids.len(),
                    score10(g.total_milli, g.max_milli)
                )
            })
            .collect();
        let max_milli: i64 = session.exam.questions.iter().map(|q| q.points_milli).sum();
        format!(
            "{{\"ok\":true,\"session\":{{\"id\":{},\"exam_id\":{},\"title\":{},\
             \"subject\":{},\"grade\":{},\"class_name\":{},\"state\":{},\
             \"started_unix\":{},\"ends_unix\":{},\"remaining_secs\":{},\
             \"duration_mins\":{},\"show_score\":{},\"lock_internet\":{},\
             \"question_count\":{},\"max_milli\":{},\
             \"summary\":{{\"total\":{},\"ready\":{},\"submitted\":{},\
             \"pending_essay\":{}}},\"students\":[{}]}}}}",
            jstr(&session.id),
            jstr(&session.exam.id),
            jstr(&session.exam.title),
            jstr(&session.exam.subject),
            jstr(&session.exam.grade),
            jstr(&session.class_name),
            jstr(session.state.as_str()),
            session.started_unix,
            session.ends_unix,
            session.remaining_secs(now),
            session.duration_mins,
            session.show_score,
            session.lock_internet,
            session.exam.questions.len(),
            max_milli,
            session.roster.len(),
            ready,
            submitted,
            pending_total,
            students.join(",")
        )
    }

    /// Gói phát đề cho từng máy trong danh sách lớp:
    /// `(machine_id, session_id, student_name, class_name, remaining_secs,
    /// show_score, payload)`. Payload là `student_payload_json` với seed
    /// riêng và bài làm đã nhận trước đó (máy kết nối lại làm tiếp đúng
    /// chỗ cũ). Ca đã kết thúc thì rỗng; hết giờ vẫn trả với
    /// `remaining_secs = 0` để máy niêm phong bài.
    pub fn start_payloads(&self) -> Vec<(String, String, String, String, i64, bool, String)> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        if session.state == SessionState::Finished {
            return Vec::new();
        }
        let remaining = session.remaining_secs(now_unix());
        session
            .roster
            .iter()
            .map(|student| {
                (
                    student.machine_id.clone(),
                    session.id.clone(),
                    student.name.clone(),
                    session.class_name.clone(),
                    remaining,
                    session.show_score,
                    student_payload_json(&session.exam, student.seed, &student.answers),
                )
            })
            .collect()
    }

    /// Payload phát lại cho đúng một máy khi kết nối lại/mở lại bài;
    /// máy đã nộp thì không phát lại.
    pub fn start_payload_for(
        &self,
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
        self.start_payloads()
            .into_iter()
            .find(|p| p.0 == machine_id)
    }

    /// Nhận một gói bài làm từ máy học sinh. Chỉ gói có `seq` mới hơn gói
    /// đã nhận mới được áp dụng; đã nộp thì chốt (gói sau bị từ chối, trừ
    /// khi giáo viên mở lại); hết giờ/kết thúc ca vẫn nhận gói niêm phong
    /// `submitted=true` để không mất bài, nhưng không nhận sửa bài nữa.
    /// Mỗi lần nhận đều lưu xuống đĩa trước khi xác nhận.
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
        let Some(session) = &inner.session else {
            return Err("Hiện không có ca kiểm tra nào đang mở.".to_string());
        };
        if session.id != session_id {
            return Err("Gói bài làm thuộc ca kiểm tra khác, đã bỏ qua.".to_string());
        }
        let Some(student) = session.student(machine_id) else {
            return Err(format!(
                "Máy {machine_id} không nằm trong danh sách lớp của ca này."
            ));
        };
        if seq <= student.seq {
            return Ok((false, "stale".to_string()));
        }
        if student.submitted {
            return Ok((false, "sealed".to_string()));
        }
        if session.state != SessionState::Running && !submitted {
            return Ok((false, session.state.as_str().to_string()));
        }
        // Sửa trên bản sao, lưu đĩa xong mới thay vào bộ nhớ: lưu lỗi thì
        // gói này coi như chưa nhận, máy học sinh gửi lại với cùng seq.
        let mut next = session.clone();
        let now = now_unix();
        let target = next
            .student_mut(machine_id)
            .expect("đã kiểm tra máy thuộc danh sách lớp");
        target.seq = seq;
        target.answers = answers;
        target.focus = focus;
        target.last_seen_unix = Some(now);
        if submitted {
            target.submitted = true;
            target.submitted_unix = Some(now);
            target.collect_requested = false;
        }
        persist_session(&inner.data_dir, Some(&next))?;
        inner.session = Some(next);
        Ok((
            true,
            if submitted { "submitted" } else { "accepted" }.to_string(),
        ))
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
            if session.state == SessionState::Finished {
                return Err("Ca kiểm tra đã kết thúc, không gia hạn được nữa.".to_string());
            }
            let now = now_unix();
            session.ends_unix = session.ends_unix.max(now) + mins as i64 * 60;
            session.state = SessionState::Running;
            Ok(())
        })
    }

    /// Kết thúc ca: không phát đề/gia hạn nữa. Gói niêm phong gửi chậm vẫn
    /// được nhận (xem [`ExamManager::record_answer`]) để không mất bài.
    pub fn finish(&self) -> Result<(), String> {
        self.mutate_session(|session| {
            session.state = SessionState::Finished;
            for student in &mut session.roster {
                student.collect_requested = false;
            }
            Ok(())
        })
    }

    /// Mở lại bài của một máy đã nộp để học sinh sửa/nộp lại. Ca đã hết
    /// giờ/kết thúc thì ca chạy lại với tối thiểu [`REOPEN_MIN_SECS`] giây.
    pub fn reopen(&self, machine_id: &str) -> Result<(), String> {
        self.mutate_session(|session| {
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            student.submitted = false;
            student.submitted_unix = None;
            student.collect_requested = false;
            if session.state != SessionState::Running {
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
            let student = session.student_mut(machine_id).ok_or_else(|| {
                format!("Máy {machine_id} không nằm trong danh sách lớp của ca này.")
            })?;
            if !student.submitted {
                student.collect_requested = true;
            }
            Ok(())
        })
    }

    /// Đánh dấu yêu cầu thu bài mọi máy chưa nộp (nút "Thu cả lớp").
    pub fn collect_all(&self) -> Result<(), String> {
        self.mutate_session(|session| {
            for student in &mut session.roster {
                if !student.submitted {
                    student.collect_requested = true;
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
                .filter(|s| s.collect_requested && !s.submitted)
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
            .map(|s| s.state == SessionState::Running && s.lock_internet)
            .unwrap_or(false)
    }

    /// Chuyển ca đang chạy sang hết giờ nếu đã qua `ends_unix`.
    /// Trả `true` đúng lần chuyển trạng thái đó.
    pub fn expire_if_needed(&self) -> bool {
        let mut inner = self.lock();
        expire_locked(&mut inner)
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
        persist_session(&inner.data_dir, Some(&next))?;
        inner.session = Some(next);
        Ok(())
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
                let row = format!(
                    "{{\"machine_id\":{},\"student_id\":{},\"name\":{},\"qid\":{},\
                     \"question_text\":{},\"max_milli\":{},\"answer_text\":{},\
                     \"points_milli\":{},\"comment\":{},\"submitted\":{}}}",
                    jstr(&student.machine_id),
                    jstr(&student.student_id),
                    jstr(&student.name),
                    jstr(&question.id),
                    jstr(&question.text),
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
        let mut out = String::from("\u{feff}");
        out.push_str(&EXPORT_HEADER.join(","));
        out.push_str("\r\n");
        for row in &rows {
            let cells: Vec<String> = row.cells().iter().map(|c| csv_cell(c)).collect();
            out.push_str(&cells.join(","));
            out.push_str("\r\n");
        }
        out
    }

    /// Bảng điểm XLSX (zip stored, sheet inlineStr, cột điểm thang 10 là
    /// số). Chưa có ca thì file chỉ có dòng tiêu đề.
    pub fn export_xlsx(&self) -> Vec<u8> {
        let rows = self.export_rows();
        build_xlsx(&rows)
    }

    fn export_rows(&self) -> Vec<ExportRow> {
        let mut inner = self.lock();
        expire_locked(&mut inner);
        let Some(session) = &inner.session else {
            return Vec::new();
        };
        session
            .roster
            .iter()
            .enumerate()
            .map(|(idx, student)| {
                let g = grade_student(session, student);
                let absent = student.seq == 0 && student.last_seen_unix.is_none();
                let status = if absent {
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
                    total_milli: g.total_milli,
                    // Vắng: để trống điểm thay vì 0 để không lẫn với bài 0 điểm.
                    score10: if absent {
                        None
                    } else {
                        Some(score10(g.total_milli, g.max_milli))
                    },
                    note,
                }
            })
            .collect()
    }
}

const EXPORT_HEADER: [&str; 12] = [
    "STT",
    "Mã học sinh",
    "Họ tên",
    "Lớp",
    "Máy",
    "Trạng thái",
    "Đã trả lời",
    "Điểm tự động",
    "Điểm tự luận",
    "Điểm tổng",
    "Điểm thang 10",
    "Ghi chú",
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
    total_milli: i64,
    score10: Option<f64>,
    note: String,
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
            milli_json(self.total_milli),
            self.score10.map(|s| format!("{s:.2}")).unwrap_or_default(),
            self.note.clone(),
        ]
    }
}

fn csv_cell(s: &str) -> String {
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
        // Lưu trạng thái mới; lỗi đĩa không chặn việc hết giờ trong bộ nhớ
        // (khởi động lại sẽ tự suy ra hết giờ từ ends_unix).
        let _ = persist_session(&inner.data_dir, Some(session));
    }
    true
}

/// Định dạng file ca thi: dòng đầu là dấu hiệu phiên bản, mỗi dòng sau là
/// các trường tách bằng tab đã escape (xem [`esc`]). Bản chụp đề và bài làm
/// dùng chính serialize/encode của common rồi escape thành một trường.
fn persist_session(data_dir: &Path, session: Option<&Session>) -> Result<(), String> {
    let path = data_dir.join(SESSION_FILE);
    let Some(session) = session else {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Không xóa được file ca thi: {e}")),
        };
    };
    let mut out = String::from("QLPM_EXAM_SESSION_V1\n");
    out.push_str(&format!(
        "session\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        esc(&session.id),
        esc(&session.exam.id),
        esc(&session.class_name),
        session.duration_mins,
        session.started_unix,
        session.ends_unix,
        session.show_score as u8,
        session.lock_internet as u8,
        session.state.as_str()
    ));
    out.push_str(&format!(
        "exam_snapshot\t{}\n",
        esc(&serialize_exam(&session.exam))
    ));
    for student in &session.roster {
        out.push_str(&format!(
            "student\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&student.student_id),
            esc(&student.name),
            esc(&student.machine_id),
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
        for (qid, points, comment) in &student.essay_scores {
            out.push_str(&format!(
                "essay\t{}\t{}\t{}\t{}\n",
                esc(&student.machine_id),
                esc(qid),
                points,
                esc(comment)
            ));
        }
    }
    atomic_write(&path, out.as_bytes())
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
                    seed: fields[4].parse().unwrap_or(1),
                    seq: fields[5].parse().unwrap_or(0),
                    submitted: fields[6] == "1",
                    submitted_unix: fields[7].parse().ok(),
                    focus: fields[8].parse().unwrap_or(0),
                    last_seen_unix: fields[9].parse().ok(),
                    collect_requested: fields[10] == "1",
                    answers: decode_answers(&fields[11]).unwrap_or_default(),
                    essay_scores: Vec::new(),
                });
            }
            Some("essay") if fields.len() >= 5 => {
                essay_rows.push((
                    fields[1].clone(),
                    fields[2].clone(),
                    fields[3].parse().unwrap_or(0),
                    fields[4].clone(),
                ));
            }
            _ => {
                eprintln!("[exam] File ca thi có dòng không nhận diện được, bỏ qua dòng đó.");
            }
        }
    }
    let header = header?;
    let exam_id = header[2].clone();
    let exam = snapshot.or_else(|| exams.iter().find(|e| e.id == exam_id).cloned())?;
    for (machine_id, qid, points, comment) in essay_rows {
        if let Some(student) = roster.iter_mut().find(|s| s.machine_id == machine_id) {
            student.essay_scores.push((qid, points, comment));
        }
    }
    let mut session = Session {
        id: header[1].clone(),
        exam,
        class_name: header[3].clone(),
        duration_mins: header[4].parse().unwrap_or(0),
        started_unix: header[5].parse().unwrap_or(0),
        ends_unix: header[6].parse().unwrap_or(0),
        show_score: header[7] == "1",
        lock_internet: header[8] == "1",
        state: SessionState::parse(&header[9]),
        roster,
    };
    if session.state == SessionState::Running && now_unix() >= session.ends_unix {
        session.state = SessionState::Expired;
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
            } else if col == 10 {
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
}
