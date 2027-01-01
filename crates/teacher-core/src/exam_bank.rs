// Ngân hàng đề đợt 4 (v1.7.0) — file này được include! vào cuối
// exam.rs (cùng module) để dùng trực tiếp Inner/Session/StudentState mà
// không phải nới quyền truy cập khắp nơi.
//
// - Nhãn/mức độ/nguồn gốc của bộ đề lưu ở file phụ `exams/<id>.meta`,
//   KHÔNG sửa định dạng `exams/<id>.exam` (QLPM-EXAM 1/2): đề cũ vẫn đọc
//   được, bản cũ vẫn đọc được file đề (chỉ không thấy nhãn).
// - Lịch sử sử dụng lưu `exam_usage.txt`: mỗi ca một bản ghi, thống kê
//   từng câu được chụp lại (upsert theo session_id) khi ca thay đổi.
// - Gói chia sẻ `.qlpmde` / sao lưu `.qlpmbk`: phong bì văn bản có kiểm
//   tra SHA-256; có mật khẩu thì toàn bộ nội dung (gồm đáp án) mã hóa
//   ChaCha20-Poly1305, khóa dẫn xuất PBKDF2-HMAC-SHA256. Gói chia sẻ
//   kèm đáp án BẮT BUỘC có mật khẩu; gói không kèm đáp án đã gỡ đáp án
//   thật (strip_exam_answers) nên không cần mật khẩu.

const USAGE_FILE: &str = "exam_usage.txt";
const PACKAGE_MAX_PLAINTEXT: usize = 36 * 1024 * 1024;
const PACKAGE_PBKDF2_ITERATIONS: u32 = 210_000;
const LEVELS: [&str; 6] = [
    "",
    "Nhận biết",
    "Thông hiểu",
    "Vận dụng",
    "Vận dụng cao",
    "Hỗn hợp",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ExamMeta {
    level: String,
    tags: Vec<String>,
    origin: String,
    created_unix: i64,
    updated_unix: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct UsageQuestion {
    qid: String,
    kind: String,
    text: String,
    counted: usize,
    full: usize,
    partial: usize,
    wrong: usize,
    blank: usize,
    earned_milli: i64,
    max_milli: i64,
    /// Phân bố lựa chọn MCQ/Multi: (mã, số chọn, là đáp án đúng).
    distribution: Vec<(String, usize, bool)>,
    /// Độ phân biệt: % đúng trọn của nửa điểm cao trừ nửa điểm thấp
    /// (điểm phần trăm, có thể âm). None khi chưa đủ dữ liệu.
    discrimination_pct: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct UsageRecord {
    session_id: String,
    exam_id: String,
    exam_title: String,
    subject: String,
    grade: String,
    class_name: String,
    started_unix: i64,
    updated_unix: i64,
    roster_count: usize,
    counted_count: usize,
    state: String,
    questions: Vec<UsageQuestion>,
}

fn normalize_tags(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        for part in item.split([',', ';']) {
            let tag = part.trim().chars().take(40).collect::<String>();
            if !tag.is_empty()
                && !out
                    .iter()
                    .any(|t: &String| fold_vi(t) == fold_vi(&tag))
            {
                out.push(tag);
            }
            if out.len() >= 12 {
                return out;
            }
        }
    }
    out
}

fn normalize_level(raw: &str) -> Result<String, String> {
    let folded = fold_vi(raw.trim());
    for level in LEVELS {
        if fold_vi(level) == folded {
            return Ok(level.to_string());
        }
    }
    // Mức độ tự do ngắn (ví dụ "Dễ", "Khó", "Giữa kì") vẫn nhận, chỉ chặn
    // chuỗi quá dài/ký tự điều khiển.
    let level = raw.trim();
    if level.chars().count() > 30 || level.chars().any(|c| c.is_control()) {
        return Err(
            "Mức độ đề tối đa 30 ký tự (Nhận biết/Thông hiểu/Vận dụng/Vận dụng cao/Hỗn hợp)."
                .to_string(),
        );
    }
    Ok(level.to_string())
}

fn meta_path(data_dir: &Path, exam_id: &str) -> PathBuf {
    data_dir.join(EXAMS_DIR).join(format!("{exam_id}.meta"))
}

fn safe_exam_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn serialize_meta(meta: &ExamMeta) -> String {
    let mut out = String::from("QLPM-EXAM-META\t1\n");
    out.push_str(&format!(
        "meta\t{}\t{}\t{}\t{}\n",
        esc(&meta.level),
        esc(&meta.origin),
        meta.created_unix,
        meta.updated_unix
    ));
    for tag in &meta.tags {
        out.push_str(&format!("tag\t{}\n", esc(tag)));
    }
    out
}

fn deserialize_meta(text: &str) -> Option<ExamMeta> {
    let mut lines = text.lines();
    if lines.next()? != "QLPM-EXAM-META\t1" {
        return None;
    }
    let mut meta = ExamMeta::default();
    for line in lines {
        let f: Vec<String> = line.split('\t').map(unesc).collect();
        match f.first().map(|s| s.as_str()) {
            Some("meta") if f.len() >= 5 => {
                meta.level = f[1].clone();
                meta.origin = f[2].clone();
                meta.created_unix = f[3].parse().unwrap_or(0);
                meta.updated_unix = f[4].parse().unwrap_or(0);
            }
            Some("tag") if f.len() >= 2 => meta.tags.push(f[1].clone()),
            _ => {}
        }
    }
    meta.tags = normalize_tags(&meta.tags);
    Some(meta)
}

fn load_all_meta(data_dir: &Path, exams: &[Exam]) -> HashMap<String, ExamMeta> {
    let mut out = HashMap::new();
    for exam in exams {
        if !safe_exam_id(&exam.id) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(meta_path(data_dir, &exam.id)) {
            if let Some(meta) = deserialize_meta(&text) {
                out.insert(exam.id.clone(), meta);
            }
        }
    }
    out
}

fn persist_meta(data_dir: &Path, exam_id: &str, meta: &ExamMeta) -> Result<(), String> {
    if !safe_exam_id(exam_id) {
        return Err("Mã bộ đề không hợp lệ.".to_string());
    }
    atomic_write(&meta_path(data_dir, exam_id), serialize_meta(meta).as_bytes())
}

// ---------- Lịch sử sử dụng ----------

fn serialize_usage(records: &[UsageRecord]) -> String {
    let mut out = String::from("QLPM-EXAM-USAGE\t1\n");
    for r in records {
        out.push_str(&format!(
            "session\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&r.session_id),
            esc(&r.exam_id),
            esc(&r.exam_title),
            esc(&r.subject),
            esc(&r.grade),
            esc(&r.class_name),
            r.started_unix,
            r.updated_unix,
            r.roster_count,
            r.counted_count,
            esc(&r.state)
        ));
        for q in &r.questions {
            let dist: Vec<String> = q
                .distribution
                .iter()
                .map(|(id, count, correct)| format!("{}:{}:{}", esc(id), count, *correct as u8))
                .collect();
            out.push_str(&format!(
                "q\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                esc(&r.session_id),
                esc(&q.qid),
                esc(&q.kind),
                esc(&q.text),
                q.counted,
                q.full,
                q.partial,
                q.wrong,
                q.blank,
                q.earned_milli,
                q.max_milli,
                q.discrimination_pct
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".to_string())
            ));
            // Phân bố để dòng riêng: mã phương án đã escape, ngăn bằng dấu phẩy
            // không xuất hiện trong mã (A/B/C…).
            out.push_str(&format!(
                "dist\t{}\t{}\t{}\n",
                esc(&r.session_id),
                esc(&q.qid),
                dist.join(",")
            ));
        }
    }
    out
}

fn deserialize_usage(text: &str) -> Vec<UsageRecord> {
    let mut lines = text.lines();
    if lines.next() != Some("QLPM-EXAM-USAGE\t1") {
        return Vec::new();
    }
    let mut records: Vec<UsageRecord> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<String> = line.split('\t').map(unesc).collect();
        match f.first().map(|s| s.as_str()) {
            Some("session") if f.len() >= 12 => records.push(UsageRecord {
                session_id: f[1].clone(),
                exam_id: f[2].clone(),
                exam_title: f[3].clone(),
                subject: f[4].clone(),
                grade: f[5].clone(),
                class_name: f[6].clone(),
                started_unix: f[7].parse().unwrap_or(0),
                updated_unix: f[8].parse().unwrap_or(0),
                roster_count: f[9].parse().unwrap_or(0),
                counted_count: f[10].parse().unwrap_or(0),
                state: f[11].clone(),
                questions: Vec::new(),
            }),
            Some("q") if f.len() >= 13 => {
                if let Some(record) = records.iter_mut().find(|r| r.session_id == f[1]) {
                    record.questions.push(UsageQuestion {
                        qid: f[2].clone(),
                        kind: f[3].clone(),
                        text: f[4].clone(),
                        counted: f[5].parse().unwrap_or(0),
                        full: f[6].parse().unwrap_or(0),
                        partial: f[7].parse().unwrap_or(0),
                        wrong: f[8].parse().unwrap_or(0),
                        blank: f[9].parse().unwrap_or(0),
                        earned_milli: f[10].parse().unwrap_or(0),
                        max_milli: f[11].parse().unwrap_or(0),
                        distribution: Vec::new(),
                        discrimination_pct: f[12].parse().ok(),
                    });
                }
            }
            Some("dist") if f.len() >= 4 => {
                if let Some(record) = records.iter_mut().find(|r| r.session_id == f[1]) {
                    if let Some(q) = record.questions.iter_mut().find(|q| q.qid == f[2]) {
                        q.distribution = f[3]
                            .split(',')
                            .filter(|s| !s.is_empty())
                            .filter_map(|item| {
                                let mut parts = item.rsplitn(3, ':');
                                let correct = parts.next()? == "1";
                                let count: usize = parts.next()?.parse().ok()?;
                                let id = unesc(parts.next()?);
                                Some((id, count, correct))
                            })
                            .collect();
                    }
                }
            }
            _ => {}
        }
    }
    records
}

fn load_usage(data_dir: &Path) -> Vec<UsageRecord> {
    std::fs::read_to_string(data_dir.join(USAGE_FILE))
        .map(|text| deserialize_usage(&text))
        .unwrap_or_default()
}

fn persist_usage(data_dir: &Path, records: &[UsageRecord]) -> Result<(), String> {
    atomic_write(
        &data_dir.join(USAGE_FILE),
        serialize_usage(records).as_bytes(),
    )
}

/// Chụp thống kê từng câu của ca hiện tại vào lịch sử (upsert theo
/// session_id). Học sinh được tính khi đã vào bài (có bản lưu/đã nộp/
/// đã thấy mặt), cùng quy ước với stats_json đợt 2.
fn usage_snapshot(session: &Session) -> UsageRecord {
    let counted: Vec<&StudentState> = session
        .roster
        .iter()
        .filter(|st| st.seq > 0 || st.submitted || st.last_seen_unix.is_some())
        .collect();
    // Tổng điểm từng học sinh để chia nửa cao/thấp tính độ phân biệt.
    let mut totals: Vec<(String, i64)> = counted
        .iter()
        .map(|st| {
            (
                st.machine_id.clone(),
                grade_student(session, st).total_milli,
            )
        })
        .collect();
    totals.sort_by_key(|(_, total)| *total);
    let half = totals.len() / 2;
    let low_machines: HashSet<&str> = totals[..half].iter().map(|(m, _)| m.as_str()).collect();
    let high_machines: HashSet<&str> = totals[totals.len().saturating_sub(half)..]
        .iter()
        .map(|(m, _)| m.as_str())
        .collect();

    let mut questions = Vec::new();
    for (qi, q) in session.exam.questions.iter().enumerate() {
        let mut uq = UsageQuestion {
            qid: q.id.clone(),
            kind: kind_str(&q.kind).to_string(),
            text: q.text.chars().take(300).collect(),
            counted: counted.len(),
            max_milli: q.points_milli,
            ..Default::default()
        };
        if matches!(q.kind, Kind::Mcq | Kind::Multi) {
            uq.distribution = q
                .options
                .iter()
                .map(|(oid, _)| (oid.clone(), 0usize, q.correct.contains(oid)))
                .collect();
        }
        let (mut high_full, mut high_n, mut low_full, mut low_n) = (0usize, 0usize, 0usize, 0usize);
        let mut scored_n = 0usize;
        for student in &counted {
            let answer = student.answers.iter().rev().find(|a| a.qid == q.id);
            let g = grade(&session.exam, &student.answers);
            let (_, auto_earned, _, full_flag) = &g.per_question[qi];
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
            // Tự luận chờ chấm không vào thống kê điểm (không phải 0).
            if !(q.kind == Kind::Essay && answered && essay_score.is_none()) {
                scored_n += 1;
                uq.earned_milli += earned;
            }
            if !answered {
                uq.blank += 1;
            } else if q.kind == Kind::Essay && essay_score.is_none() {
                // chờ chấm
            } else if earned >= q.points_milli && q.points_milli > 0 {
                uq.full += 1;
            } else if earned > 0 {
                uq.partial += 1;
            } else {
                uq.wrong += 1;
            }
            let full_flag = &if q.kind == Kind::Essay {
                essay_score.map(|p| p >= q.points_milli && q.points_milli > 0)
            } else {
                *full_flag
            };
            if let Some(answer) = answer {
                for v in &answer.values {
                    let id = v.trim().to_ascii_uppercase();
                    if let Some(row) = uq.distribution.iter_mut().find(|(mid, _, _)| *mid == id) {
                        row.1 += 1;
                    }
                }
            }
            if half >= 3 {
                if high_machines.contains(student.machine_id.as_str()) {
                    high_n += 1;
                    if *full_flag == Some(true) {
                        high_full += 1;
                    }
                } else if low_machines.contains(student.machine_id.as_str()) {
                    low_n += 1;
                    if *full_flag == Some(true) {
                        low_full += 1;
                    }
                }
            }
        }
        uq.counted = scored_n;
        if high_n >= 3 && low_n >= 3 {
            let high_pct = high_full as i64 * 100 / high_n as i64;
            let low_pct = low_full as i64 * 100 / low_n as i64;
            uq.discrimination_pct = Some(high_pct - low_pct);
        }
        questions.push(uq);
    }
    UsageRecord {
        session_id: session.id.clone(),
        exam_id: session.exam.id.clone(),
        exam_title: session.exam.title.clone(),
        subject: session.exam.subject.clone(),
        grade: session.exam.grade.clone(),
        class_name: session.class_name.clone(),
        started_unix: session.started_unix,
        updated_unix: now_unix(),
        roster_count: session.roster.len(),
        counted_count: counted.len(),
        state: session.state.as_str().to_string(),
        questions,
    }
}

fn upsert_usage_locked(inner: &mut Inner) {
    let Some(session) = &inner.session else {
        return;
    };
    let snapshot = usage_snapshot(session);
    if let Some(existing) = inner
        .usage
        .iter_mut()
        .find(|r| r.session_id == snapshot.session_id)
    {
        *existing = snapshot;
    } else {
        inner.usage.push(snapshot);
    }
    // Lịch sử là dữ liệu phụ trợ: lỗi ghi không chặn ca thi, nhưng ghi
    // log để giáo viên biết khi kiểm tra.
    if let Err(e) = persist_usage(&inner.data_dir, &inner.usage) {
        eprintln!("[exam] Không lưu được lịch sử sử dụng đề: {e}");
    }
}

// ---------- Cảnh báo chất lượng câu hỏi ----------

#[derive(Debug, Clone, PartialEq)]
struct QuestionWarning {
    level: &'static str, // "danger" | "warn" | "info"
    code: &'static str,
    message: String,
}

/// Cảnh báo từ số liệu gộp nhiều ca. Chỉ kết luận khi đủ mẫu (>= 10 bài
/// đã tính); mẫu nhỏ trả cảnh báo info "chưa đủ dữ liệu" thay vì đoán.
fn usage_warnings(
    counted: usize,
    full: usize,
    wrong: usize,
    blank: usize,
    avg_pct: f64,
    distribution: &[(String, usize, bool)],
    discrimination_pct: Option<i64>,
) -> Vec<QuestionWarning> {
    let mut out = Vec::new();
    if counted == 0 {
        return out;
    }
    if counted < 10 {
        out.push(QuestionWarning {
            level: "info",
            code: "small_sample",
            message: format!(
                "Mới có {counted} bài làm câu này, chưa đủ dữ liệu để kết luận độ khó (cần từ 10 bài)."
            ),
        });
        return out;
    }
    let full_pct = full as f64 * 100.0 / counted as f64;
    let blank_pct = blank as f64 * 100.0 / counted as f64;
    if avg_pct >= 95.0 && full_pct >= 90.0 {
        out.push(QuestionWarning {
            level: "warn",
            code: "too_easy",
            message: format!(
                "Câu quá dễ: điểm trung bình {avg_pct:.0}%, {full_pct:.0}% làm đúng trọn. Cân nhắc nâng mức độ hoặc thay phương án nhiễu."
            ),
        });
    } else if avg_pct <= 20.0 {
        out.push(QuestionWarning {
            level: "danger",
            code: "too_hard",
            message: format!(
                "Câu quá khó hoặc có vấn đề: điểm trung bình chỉ {avg_pct:.0}%. Thầy xem lại nội dung, đáp án và mức độ đã dạy."
            ),
        });
    } else if avg_pct < 35.0 {
        out.push(QuestionWarning {
            level: "warn",
            code: "hard",
            message: format!(
                "Câu khó: điểm trung bình {avg_pct:.0}%. Chỉ giữ nếu đây là câu phân loại học sinh giỏi."
            ),
        });
    }
    if blank_pct >= 40.0 {
        out.push(QuestionWarning {
            level: "warn",
            code: "many_blank",
            message: format!(
                "{blank_pct:.0}% học sinh bỏ trống câu này — có thể câu khó hiểu, thiếu dữ kiện hoặc hết thời gian."
            ),
        });
    }
    // Dấu hiệu đáp án sai: phương án sai được chọn nhiều hơn đáp án đúng
    // và chiếm tỉ lệ lớn, hoặc học sinh điểm cao làm đúng ít hơn nhóm
    // điểm thấp (độ phân biệt âm).
    let correct_max = distribution
        .iter()
        .filter(|(_, _, c)| *c)
        .map(|(_, count, _)| *count)
        .max()
        .unwrap_or(0);
    for (id, count, is_correct) in distribution {
        if !is_correct && *count > correct_max && *count * 100 >= counted * 35 {
            out.push(QuestionWarning {
                level: "danger",
                code: "suspected_wrong_key",
                message: format!(
                    "Dấu hiệu đáp án có thể sai: phương án {id} (đang tính là sai) được {count}/{counted} học sinh chọn, nhiều hơn đáp án đúng ({correct_max}). Thầy kiểm tra lại đáp án câu này."
                ),
            });
        }
    }
    if let Some(disc) = discrimination_pct {
        if disc < 0 {
            out.push(QuestionWarning {
                level: "danger",
                code: "negative_discrimination",
                message: format!(
                    "Dấu hiệu đáp án có thể sai: nhóm học sinh điểm cao làm đúng câu này ít hơn nhóm điểm thấp (độ phân biệt {disc} điểm %). Thầy kiểm tra lại đáp án/đề câu này."
                ),
            });
        } else if disc < 10 && avg_pct < 90.0 {
            out.push(QuestionWarning {
                level: "info",
                code: "low_discrimination",
                message: format!(
                    "Câu phân biệt học sinh yếu (độ phân biệt {disc} điểm %): học sinh giỏi và yếu làm đúng gần như nhau."
                ),
            });
        }
    }
    if counted >= 20 {
        for (id, count, is_correct) in distribution {
            if !is_correct && *count == 0 {
                out.push(QuestionWarning {
                    level: "info",
                    code: "dead_distractor",
                    message: format!(
                        "Phương án nhiễu {id} chưa học sinh nào chọn sau {counted} bài — phương án này không gây nhiễu, cân nhắc thay."
                    ),
                });
            }
        }
    }
    let _ = wrong;
    out
}

/// Cảnh báo tĩnh không cần lịch sử: đáp án lộ dấu hiệu (dài bất thường),
/// phương án trùng nội dung (validate đã chặn khi lưu, nhưng đề nhập từ
/// gói cũ/dựng tay vẫn rà lại).
fn static_question_warnings(exam: &Exam) -> Vec<(String, QuestionWarning)> {
    let mut out = Vec::new();
    for q in &exam.questions {
        if matches!(q.kind, Kind::Mcq | Kind::Multi) && q.options.len() >= 3 {
            let correct_lens: Vec<usize> = q
                .options
                .iter()
                .filter(|(id, _)| q.correct.contains(id))
                .map(|(_, text)| text.chars().count())
                .collect();
            let wrong_lens: Vec<usize> = q
                .options
                .iter()
                .filter(|(id, _)| !q.correct.contains(id))
                .map(|(_, text)| text.chars().count())
                .collect();
            if let (Some(&clen), false) = (correct_lens.iter().max(), wrong_lens.is_empty()) {
                let wrong_max = *wrong_lens.iter().max().unwrap_or(&0);
                let wrong_avg = wrong_lens.iter().sum::<usize>() / wrong_lens.len().max(1);
                if clen >= 30 && clen > wrong_max * 2 && clen > wrong_avg * 3 {
                    out.push((
                        q.id.clone(),
                        QuestionWarning {
                            level: "info",
                            code: "correct_option_too_long",
                            message:
                                "Đáp án đúng dài hơn hẳn các phương án còn lại — học sinh có thể đoán theo độ dài. Cân nhắc viết các phương án dài gần nhau."
                                    .to_string(),
                        },
                    ));
                }
            }
            for (id, text) in &q.options {
                let folded = fold_vi(text.trim());
                if (folded.contains("tat ca") && folded.contains("dung"))
                    || folded.contains("khong co dap an")
                {
                    out.push((
                        q.id.clone(),
                        QuestionWarning {
                            level: "info",
                            code: "all_of_above",
                            message: format!(
                                "Phương án {id} dạng “tất cả đều đúng/không có đáp án” dễ bị đoán và khó đảo đề; cân nhắc viết lại thành nội dung cụ thể."
                            ),
                        },
                    ));
                }
            }
        }
    }
    out
}

// ---------- Gói chia sẻ / sao lưu ----------

#[derive(Debug, Clone, Default)]
struct PackageExam {
    exam: Exam,
    meta: ExamMeta,
    has_answers: bool,
}

#[derive(Debug, Clone, Default)]
struct PackageData {
    kind: String, // "share" | "backup"
    created_unix: i64,
    encrypted: bool,
    exams: Vec<PackageExam>,
    usage: Vec<UsageRecord>,
    session_text: Option<String>,
    archived_session_texts: Vec<String>,
    scoreboard_csv: Option<String>,
    scoreboard_xlsx_b64: Option<String>,
    /// File thực hành đã thu: (đường dẫn tương đối trong server_data, dữ liệu).
    practical_files: Vec<(String, Vec<u8>)>,
}

fn package_plaintext(data: &PackageData) -> String {
    let mut out = String::from("QLPM-EXAM-PACKAGE-CONTENT\t1\n");
    out.push_str(&format!(
        "package\t{}\t{}\n",
        esc(&data.kind),
        data.created_unix
    ));
    for item in &data.exams {
        out.push_str(&format!(
            "exam\t{}\t{}\n",
            item.has_answers as u8,
            esc(&serialize_exam(&item.exam))
        ));
        out.push_str(&format!(
            "meta\t{}\t{}\n",
            esc(&item.exam.id),
            esc(&serialize_meta(&item.meta))
        ));
    }
    if !data.usage.is_empty() {
        out.push_str(&format!(
            "usage\t{}\n",
            esc(&serialize_usage(&data.usage))
        ));
    }
    if let Some(session) = &data.session_text {
        out.push_str(&format!("session\t{}\n", esc(session)));
    }
    for session in &data.archived_session_texts { out.push_str(&format!("archived_session\t{}\n",esc(session))); }
    if let Some(csv) = &data.scoreboard_csv {
        out.push_str(&format!("scoreboard_csv\t{}\n", esc(csv)));
    }
    if let Some(xlsx) = &data.scoreboard_xlsx_b64 {
        out.push_str(&format!("scoreboard_xlsx\t{}\n", esc(xlsx)));
    }
    for (relative, bytes) in &data.practical_files {
        out.push_str(&format!(
            "practical_file\t{}\t{}\t{}\n",
            esc(relative),
            hex_encode(&sha256(bytes)),
            base64_encode(bytes)
        ));
    }
    out
}

fn parse_package_plaintext(text: &str) -> Result<PackageData, String> {
    let mut lines = text.lines();
    if lines.next() != Some("QLPM-EXAM-PACKAGE-CONTENT\t1") {
        return Err("Nội dung gói không đúng định dạng QLPM-AI (có thể file bị hỏng hoặc không phải gói đề).".to_string());
    }
    let mut data = PackageData::default();
    let mut metas: HashMap<String, ExamMeta> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let f: Vec<String> = line.split('\t').map(unesc).collect();
        match f.first().map(|s| s.as_str()) {
            Some("package") if f.len() >= 3 => {
                data.kind = f[1].clone();
                data.created_unix = f[2].parse().unwrap_or(0);
            }
            Some("exam") if f.len() >= 3 => {
                let exam = deserialize_exam(&f[2])
                    .map_err(|e| format!("Một bộ đề trong gói bị hỏng: {e}"))?;
                if !safe_exam_id(&exam.id) {
                    return Err(format!(
                        "Bộ đề “{}” trong gói có mã không hợp lệ, gói bị từ chối để bảo vệ thư mục dữ liệu.",
                        exam.title
                    ));
                }
                data.exams.push(PackageExam {
                    has_answers: f[1] == "1",
                    exam,
                    meta: ExamMeta::default(),
                });
            }
            Some("meta") if f.len() >= 3 => {
                if let Some(meta) = deserialize_meta(&f[2]) {
                    metas.insert(f[1].clone(), meta);
                }
            }
            Some("usage") if f.len() >= 2 => data.usage = deserialize_usage(&f[1]),
            Some("session") if f.len() >= 2 => data.session_text = Some(f[1].clone()),
            Some("archived_session") if f.len() >= 2 => data.archived_session_texts.push(f[1].clone()),
            Some("scoreboard_csv") if f.len() >= 2 => data.scoreboard_csv = Some(f[1].clone()),
            Some("scoreboard_xlsx") if f.len() >= 2 => {
                data.scoreboard_xlsx_b64 = Some(f[1].clone())
            }
            Some("practical_file") if f.len() >= 4 => {
                let relative = f[1].clone();
                if !safe_practical_relative(&relative) {
                    return Err(format!(
                        "Gói chứa đường dẫn file không an toàn ({relative}), gói bị từ chối."
                    ));
                }
                let bytes = base64_decode(&f[3])
                    .ok_or_else(|| format!("File thực hành {relative} trong gói bị hỏng."))?;
                if hex_encode(&sha256(&bytes)) != f[2] {
                    return Err(format!(
                        "File thực hành {relative} trong gói không khớp mã kiểm tra SHA-256 (file đã bị sửa/hỏng)."
                    ));
                }
                data.practical_files.push((relative, bytes));
            }
            _ => {
                return Err(
                    "Gói chứa dòng dữ liệu không nhận diện được; có thể gói tạo bởi bản QLPM-AI mới hơn. Thầy cập nhật chương trình rồi nhập lại."
                        .to_string(),
                )
            }
        }
    }
    if data.kind != "share" && data.kind != "backup" {
        return Err("Gói không khai loại chia sẻ/sao lưu hợp lệ.".to_string());
    }
    if data.kind == "share"
        && (data.session_text.is_some() || !data.archived_session_texts.is_empty()
            || data.scoreboard_csv.is_some()
            || data.scoreboard_xlsx_b64.is_some()
            || !data.usage.is_empty()
            || !data.practical_files.is_empty())
    {
        return Err(
            "Gói chia sẻ chứa ca thi/bảng điểm/file thực hành không đúng định dạng; gói bị từ chối."
                .to_string(),
        );
    }
    {
        let mut seen_ids: Vec<&str> = Vec::new();
        for item in &data.exams {
            if seen_ids.contains(&item.exam.id.as_str()) {
                return Err(format!(
                    "Gói chứa hai bộ đề cùng mã “{}”; gói bị từ chối.",
                    item.exam.id
                ));
            }
            seen_ids.push(item.exam.id.as_str());
        }
        let mut seen_files: Vec<&str> = Vec::new();
        for (relative, _) in &data.practical_files {
            if seen_files.contains(&relative.as_str()) {
                return Err(format!(
                    "Gói chứa hai file thực hành cùng đường dẫn {relative}; gói bị từ chối."
                ));
            }
            seen_files.push(relative.as_str());
        }
    }
    for item in &mut data.exams {
        if let Some(meta) = metas.remove(&item.exam.id) {
            item.meta = meta;
        }
        // Kiểm tra nội dung từng đề: đề kèm đáp án phải hợp lệ trọn vẹn;
        // đề không kèm đáp án được phép thiếu đáp án nhưng phần còn lại
        // (câu hỏi, phương án, ảnh, điểm) vẫn phải hợp lệ.
        let errors: Vec<String> = validate_exam(&item.exam)
            .into_iter()
            .filter(|e| {
                item.has_answers
                    || !(e.contains("chưa đánh dấu đáp án")
                        || e.contains("chưa có đáp án")
                        || e.contains("thiếu đáp án")
                        || e.contains("chưa đánh dấu ý đúng")
                        || e.contains("chưa có đáp án ghép")
                        || e.contains("số đáp án"))
            })
            .collect();
        if !errors.is_empty() {
            return Err(format!(
                "Bộ đề “{}” trong gói không hợp lệ:\n{}",
                item.exam.title,
                errors.join("\n")
            ));
        }
        if item.has_answers && exam_missing_answers(&item.exam) > 0 {
            return Err(format!(
                "Bộ đề “{}” khai là kèm đáp án nhưng còn câu thiếu đáp án; gói bị từ chối.",
                item.exam.title
            ));
        }
        if !item.has_answers {
            // Khai không kèm đáp án: gỡ thật mọi đáp án còn sót, kể cả
            // đề mới đánh dấu một phần (trước đây chỉ gỡ khi đủ đáp án
            // nên đáp án đã đánh dấu vẫn lộ trong gói nháp).
            item.exam = strip_exam_answers(&item.exam);
        }
    }
    Ok(data)
}

fn safe_practical_relative(relative: &str) -> bool {
    let normalized = relative.replace('\\', "/");
    normalized.starts_with("exam_practical/")
        && !normalized.contains("..")
        && !normalized.starts_with('/')
        && !normalized.contains(':')
        && normalized
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Đóng gói thành phong bì văn bản `.qlpmde`/`.qlpmbk`.
/// Có mật khẩu: mã hóa toàn bộ nội dung; không mật khẩu: nội dung base64
/// kèm SHA-256 để phát hiện hỏng/sửa (không phải bảo mật).
fn encode_package(data: &PackageData, password: &str) -> Result<Vec<u8>, String> {
    let plaintext = package_plaintext(data);
    if plaintext.len() > PACKAGE_MAX_PLAINTEXT {
        return Err(format!(
            "Gói quá lớn ({} MB, giới hạn {} MB). Thầy xuất ít bộ đề hơn hoặc xóa bớt file thực hành đã thu cũ rồi sao lưu lại.",
            plaintext.len() / 1024 / 1024,
            PACKAGE_MAX_PLAINTEXT / 1024 / 1024
        ));
    }
    let mut out = String::from("QLPM-EXAM-PACKAGE\t1\n");
    out.push_str(&format!("kind\t{}\n", data.kind));
    out.push_str(&format!("created\t{}\n", data.created_unix));
    if password.is_empty() {
        out.push_str("encrypted\t0\n");
        out.push_str(&format!(
            "sha256\t{}\n",
            hex_encode(&sha256(plaintext.as_bytes()))
        ));
        out.push_str(&format!("payload\t{}\n", base64_encode(plaintext.as_bytes())));
    } else {
        if password.chars().count() < 8 {
            return Err("Mật khẩu gói phải từ 8 ký tự trở lên để bảo vệ đáp án.".to_string());
        }
        let salt = random_bytes(16);
        let nonce_bytes = random_bytes(12);
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&nonce_bytes);
        let key = pbkdf2_hmac_sha256(
            password.as_bytes(),
            &salt,
            PACKAGE_PBKDF2_ITERATIONS,
        );
        let aad = format!("QLPM-EXAM-PACKAGE\t1\t{}\t{}", data.kind, data.created_unix);
        let sealed = aead_seal(&key, &nonce, aad.as_bytes(), plaintext.as_bytes());
        out.push_str("encrypted\t1\n");
        out.push_str(&format!("iterations\t{PACKAGE_PBKDF2_ITERATIONS}\n"));
        out.push_str(&format!("salt\t{}\n", hex_encode(&salt)));
        out.push_str(&format!("nonce\t{}\n", hex_encode(&nonce)));
        out.push_str(&format!("payload\t{}\n", base64_encode(&sealed)));
    }
    Ok(out.into_bytes())
}

fn decode_package(bytes: &[u8], password: &str) -> Result<PackageData, String> {
    if bytes.is_empty() {
        return Err(
            "File gói đang trống (0 byte). Thầy chọn đúng file .qlpmde/.qlpmbk đã xuất."
                .to_string(),
        );
    }
    if bytes.len() > PACKAGE_MAX_PLAINTEXT * 2 {
        return Err("File gói quá lớn, không phải gói đề QLPM-AI hợp lệ.".to_string());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "File gói không đúng định dạng QLPM-AI (không phải văn bản gói đề).".to_string())?;
    let mut kind = String::new();
    let mut created: i64 = 0;
    let mut encrypted = false;
    let mut iterations = PACKAGE_PBKDF2_ITERATIONS;
    let mut salt_hex = String::new();
    let mut nonce_hex = String::new();
    let mut sha_hex = String::new();
    let mut payload_b64 = String::new();
    let mut header_ok = false;
    for line in text.lines() {
        let mut parts = line.splitn(2, '\t');
        let (key, value) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        match key {
            "QLPM-EXAM-PACKAGE" => {
                if value != "1" {
                    return Err(format!(
                        "Gói đề phiên bản {value} chưa được bản QLPM-AI này hỗ trợ. Thầy cập nhật chương trình rồi nhập lại."
                    ));
                }
                header_ok = true;
            }
            "kind" => kind = value.to_string(),
            "created" => created = value.parse().unwrap_or(0),
            "encrypted" => encrypted = value == "1",
            "iterations" => iterations = value.parse().unwrap_or(0),
            "salt" => salt_hex = value.to_string(),
            "nonce" => nonce_hex = value.to_string(),
            "sha256" => sha_hex = value.to_string(),
            "payload" => payload_b64 = value.trim().to_string(),
            "" => {}
            _ => {}
        }
    }
    if !header_ok || payload_b64.is_empty() {
        return Err(
            "File này không phải gói đề/sao lưu của QLPM-AI (.qlpmde/.qlpmbk). Thầy chọn đúng file đã xuất từ mục Ngân hàng đề."
                .to_string(),
        );
    }
    let payload = base64_decode(&payload_b64)
        .ok_or_else(|| "Nội dung gói bị hỏng (không giải mã được).".to_string())?;
    let plaintext = if encrypted {
        if password.is_empty() {
            return Err(
                "Gói này có mật khẩu bảo vệ đáp án. Thầy nhập mật khẩu người gửi đã đặt rồi kiểm tra/nhập lại."
                    .to_string(),
            );
        }
        if iterations == 0 || iterations > 2_000_000 {
            return Err("Gói khai số vòng dẫn xuất khóa không hợp lệ.".to_string());
        }
        let salt = hex_decode(&salt_hex).ok_or_else(|| "Gói thiếu muối mã hóa.".to_string())?;
        let nonce_vec =
            hex_decode(&nonce_hex).ok_or_else(|| "Gói thiếu nonce mã hóa.".to_string())?;
        if salt.len() < 8 || nonce_vec.len() != 12 {
            return Err("Thông số mã hóa của gói không hợp lệ.".to_string());
        }
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&nonce_vec);
        let key = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations);
        let aad = format!("QLPM-EXAM-PACKAGE\t1\t{kind}\t{created}");
        let opened = aead_open(&key, &nonce, aad.as_bytes(), &payload).ok_or_else(|| {
            "Không mở được gói: mật khẩu chưa đúng hoặc file gói đã bị sửa/hỏng. Thầy kiểm tra lại mật khẩu (phân biệt hoa/thường) và file gốc."
                .to_string()
        })?;
        String::from_utf8(opened)
            .map_err(|_| "Nội dung gói sau giải mã không hợp lệ.".to_string())?
    } else {
        if hex_encode(&sha256(&payload)) != sha_hex {
            return Err(
                "Gói không khớp mã kiểm tra SHA-256: file đã bị sửa hoặc hỏng khi sao chép. Thầy xin lại file gốc từ người gửi."
                    .to_string(),
            );
        }
        String::from_utf8(payload)
            .map_err(|_| "Nội dung gói không hợp lệ.".to_string())?
    };
    let mut data = parse_package_plaintext(&plaintext)?;
    data.encrypted = encrypted;
    if data.kind != kind {
        return Err("Loại gói trong phong bì không khớp nội dung; gói bị từ chối.".to_string());
    }
    Ok(data)
}

fn collect_practical_files(data_dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let root = data_dir.join("exam_practical");
    let mut out = Vec::new();
    if !root.exists() {
        return Ok(out);
    }
    fn walk(
        dir: &Path,
        data_dir: &Path,
        out: &mut Vec<(String, Vec<u8>)>,
        total: &mut usize,
    ) -> Result<(), String> {
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("Không đọc được thư mục bài thực hành đã thu: {e}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|e| format!("Không đọc được file thực hành đã thu: {e}"))?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                walk(&path, data_dir, out, total)?;
            } else if file_type.is_file() {
                let relative = path
                    .strip_prefix(data_dir)
                    .map_err(|_| "Đường dẫn file thực hành không hợp lệ.".to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                if !safe_practical_relative(&relative) {
                    continue;
                }
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("Không đọc được file {relative}: {e}"))?;
                *total += bytes.len();
                if *total > PACKAGE_MAX_PLAINTEXT {
                    return Err(format!(
                        "Bài thực hành đã thu quá lớn để đóng gói sao lưu (vượt {} MB). Thầy xuất bảng điểm và lưu riêng thư mục exam_practical trong server_data, hoặc xóa ca cũ rồi sao lưu lại.",
                        PACKAGE_MAX_PLAINTEXT / 1024 / 1024
                    ));
                }
                out.push((relative, bytes));
            }
        }
        Ok(())
    }
    let mut total = 0usize;
    walk(&root, data_dir, &mut out, &mut total)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_archived_session_texts(inner:&Inner)->Vec<String>{
    let mut out:Vec<String>=inner.archived_sessions.iter().map(serialize_session).collect();
    if let Some(active)=&inner.session { let text=serialize_session(active); if !out.contains(&text){out.push(text);} }
    out
}
fn session_text_id(text:&str)->Option<String>{for line in text.lines(){let f:Vec<String>=line.split('\t').map(unesc).collect();if f.first().map(|x|x.as_str())==Some("session")&&f.len()>=2{return Some(f[1].clone());}}None}
fn write_archived_session_texts(data_dir:&Path,texts:&[String])->Result<(),String>{
    for text in texts { if let Some(id)=session_text_id(text){ atomic_write(&archived_session_path(data_dir,&id),text.as_bytes())?; } }
    Ok(())
}
impl ExamManager {
    // ---------- Ngân hàng đề đợt 4: nhãn, nhân bản, tìm kiếm ----------

    pub fn save_exam_with_meta(
        &self,
        title: &str,
        subject: &str,
        grade_level: &str,
        level: &str,
        tags: &[String],
        text: &str,
        images: Vec<ExamImage>,
    ) -> Result<String, String> {
        let level = normalize_level(level)?;
        let exam =
            parse_exam_text_with_images(&new_id("exam"), title, subject, grade_level, text, images)
                .map_err(|errors| errors.join("\n"))?;
        let errors = validate_exam(&exam);
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        let now = now_unix();
        let meta = ExamMeta {
            level,
            tags: normalize_tags(tags),
            origin: String::new(),
            created_unix: now,
            updated_unix: now,
        };
        let mut inner = self.lock();
        let path = inner
            .data_dir
            .join(EXAMS_DIR)
            .join(format!("{}.exam", exam.id));
        atomic_write(&path, serialize_exam(&exam).as_bytes())?;
        persist_meta(&inner.data_dir, &exam.id, &meta)?;
        let id = exam.id.clone();
        inner.meta.insert(id.clone(), meta);
        inner.exams.push(exam);
        Ok(id)
    }

    /// Cập nhật đúng bộ đề đang sửa, giữ nguyên mã đề, không sinh bản trùng.
    pub fn update_exam_with_meta(&self,id:&str,title:&str,subject:&str,grade_level:&str,level:&str,tags:&[String],text:&str,images:Vec<ExamImage>)->Result<String,String>{
        if id.contains(['/', '\\']) || id.contains("..") { return Err("Mã bộ đề không hợp lệ.".into()); }
        let level=normalize_level(level)?;
        let exam=parse_exam_text_with_images(id,title,subject,grade_level,text,images).map_err(|e|e.join("\n"))?;
        let errors=validate_exam(&exam); if !errors.is_empty(){return Err(errors.join("\n"));}
        let mut inner=self.lock();
        let pos=inner.exams.iter().position(|e|e.id==id).ok_or_else(||"Không tìm thấy bộ đề đang sửa (có thể đã bị xóa).".to_string())?;
        let path=inner.data_dir.join(EXAMS_DIR).join(format!("{id}.exam"));
        atomic_write(&path,serialize_exam(&exam).as_bytes())?;
        let mut meta=inner.meta.get(id).cloned().unwrap_or_default();
        meta.level=level; meta.tags=normalize_tags(tags); meta.updated_unix=now_unix(); if meta.created_unix==0{meta.created_unix=meta.updated_unix;}
        persist_meta(&inner.data_dir,id,&meta)?;
        inner.meta.insert(id.to_string(),meta); inner.exams[pos]=exam; Ok(id.to_string())
    }
    pub fn update_exam(&self,id:&str,title:&str,subject:&str,grade_level:&str,text:&str,images:Vec<ExamImage>)->Result<String,String>{
        let (level,tags)={let inner=self.lock();let m=inner.meta.get(id).cloned().unwrap_or_default();(m.level,m.tags)};
        self.update_exam_with_meta(id,title,subject,grade_level,&level,&tags,text,images)
    }
    /// Gắn/sửa mức độ + nhãn cho bộ đề đã lưu.
    pub fn set_exam_meta(
        &self,
        id: &str,
        level: &str,
        tags: &[String],
    ) -> Result<(), String> {
        let level = normalize_level(level)?;
        let mut inner = self.lock();
        if !inner.exams.iter().any(|e| e.id == id) {
            return Err("Không tìm thấy bộ đề này (có thể đã bị xóa).".to_string());
        }
        let meta = inner.meta.entry(id.to_string()).or_default();
        meta.level = level;
        meta.tags = normalize_tags(tags);
        meta.updated_unix = now_unix();
        if meta.created_unix == 0 {
            meta.created_unix = meta.updated_unix;
        }
        let meta = meta.clone();
        persist_meta(&inner.data_dir, id, &meta)
    }

    /// Nhân bản bộ đề sang khối/môn/mức độ khác. Câu hỏi, nhóm, ảnh và
    /// đáp án giữ nguyên; mã đề mới; nguồn gốc ghi rõ nhân bản từ đề nào.
    /// Trường để trống thì giữ giá trị của đề gốc (riêng tên đề trống thì
    /// thêm "(bản sao)").
    pub fn clone_exam(
        &self,
        id: &str,
        title: &str,
        subject: &str,
        grade_level: &str,
        level: &str,
        tags: &[String],
    ) -> Result<String, String> {
        let mut inner = self.lock();
        let source = inner
            .exams
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or_else(|| "Không tìm thấy bộ đề để nhân bản.".to_string())?;
        let source_meta = inner.meta.get(id).cloned().unwrap_or_default();
        let mut exam = source.clone();
        exam.id = new_id("exam");
        exam.title = if title.trim().is_empty() {
            format!("{} (bản sao)", source.title)
        } else {
            title.trim().chars().take(160).collect()
        };
        if !subject.trim().is_empty() {
            exam.subject = subject.trim().chars().take(80).collect();
        }
        if !grade_level.trim().is_empty() {
            exam.grade = grade_level.trim().chars().take(30).collect();
        }
        let now = now_unix();
        let meta = ExamMeta {
            level: if level.trim().is_empty() {
                source_meta.level.clone()
            } else {
                normalize_level(level)?
            },
            tags: if tags.iter().all(|t| t.trim().is_empty()) {
                source_meta.tags.clone()
            } else {
                normalize_tags(tags)
            },
            origin: format!(
                "Nhân bản từ “{}” ({} {})",
                source.title, source.subject, source.grade
            ),
            created_unix: now,
            updated_unix: now,
        };
        let path = inner
            .data_dir
            .join(EXAMS_DIR)
            .join(format!("{}.exam", exam.id));
        atomic_write(&path, serialize_exam(&exam).as_bytes())?;
        persist_meta(&inner.data_dir, &exam.id, &meta)?;
        let new_id_value = exam.id.clone();
        inner.meta.insert(new_id_value.clone(), meta);
        inner.exams.push(exam);
        Ok(new_id_value)
    }

    /// Tìm kiếm/lọc ngân hàng đề: từ khóa không dấu khớp tên/môn/khối/
    /// mức độ/nhãn/nội dung câu hỏi/phương án; lọc thêm theo môn, khối,
    /// mức độ, nhãn, loại câu. Trả JSON kèm đoạn câu khớp để giáo viên
    /// nhìn thấy vì sao đề khớp (không kèm đáp án).
    pub fn bank_search_json(
        &self,
        query: &str,
        subject: &str,
        grade: &str,
        level: &str,
        tag: &str,
        kind: &str,
    ) -> String {
        let inner = self.lock();
        let q = fold_vi(query.trim());
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut rows = Vec::new();
        for exam in &inner.exams {
            let meta = inner.meta.get(&exam.id).cloned().unwrap_or_default();
            if !subject.trim().is_empty()
                && fold_vi(&exam.subject) != fold_vi(subject.trim())
            {
                continue;
            }
            if !grade.trim().is_empty() && fold_vi(&exam.grade) != fold_vi(grade.trim()) {
                continue;
            }
            if !level.trim().is_empty() && fold_vi(&meta.level) != fold_vi(level.trim()) {
                continue;
            }
            if !tag.trim().is_empty()
                && !meta
                    .tags
                    .iter()
                    .any(|t| fold_vi(t).contains(&fold_vi(tag.trim())))
            {
                continue;
            }
            if !kind.trim().is_empty()
                && !exam
                    .questions
                    .iter()
                    .any(|question| question.kind.code() == kind.trim())
            {
                continue;
            }
            let mut matched_questions: Vec<String> = Vec::new();
            if !words.is_empty() {
                let haystack_head = fold_vi(&format!(
                    "{} {} {} {} {} {}",
                    exam.title,
                    exam.subject,
                    exam.grade,
                    meta.level,
                    meta.tags.join(" "),
                    meta.origin
                ));
                let head_match = words.iter().all(|w| haystack_head.contains(w));
                for (idx, question) in exam.questions.iter().enumerate() {
                    let mut text = question.text.clone();
                    for (_, option) in question.options.iter().chain(question.right_options.iter())
                    {
                        text.push(' ');
                        text.push_str(option);
                    }
                    if let Some(group) = exam.groups.iter().find(|g| g.id == question.group_id) {
                        text.push(' ');
                        text.push_str(&group.text);
                    }
                    let folded = fold_vi(&text);
                    if words.iter().all(|w| folded.contains(w)) {
                        matched_questions.push(format!(
                            "{{\"index\":{},\"kind\":{},\"text\":{}}}",
                            idx + 1,
                            jstr(question.kind.code()),
                            jstr(&question.text.chars().take(220).collect::<String>())
                        ));
                        if matched_questions.len() >= 5 {
                            break;
                        }
                    }
                }
                if !head_match && matched_questions.is_empty() {
                    let mut combined = haystack_head.clone();
                    for question in &exam.questions {
                        combined.push(' ');
                        combined.push_str(&fold_vi(&question.text));
                    }
                    if !words.iter().all(|w| combined.contains(w)) {
                        continue;
                    }
                }
            }
            rows.push(format!(
                "{{\"id\":{},\"matched_questions\":[{}]}}",
                jstr(&exam.id),
                matched_questions.join(",")
            ));
        }
        // Danh mục lọc sẵn có để giao diện dựng danh sách chọn.
        let mut subjects: Vec<String> = Vec::new();
        let mut grades: Vec<String> = Vec::new();
        let mut levels: Vec<String> = Vec::new();
        let mut tags: Vec<String> = Vec::new();
        for exam in &inner.exams {
            for (list, value) in [
                (&mut subjects, &exam.subject),
                (&mut grades, &exam.grade),
            ] {
                if !value.trim().is_empty() && !list.contains(value) {
                    list.push(value.clone());
                }
            }
            if let Some(meta) = inner.meta.get(&exam.id) {
                if !meta.level.is_empty() && !levels.contains(&meta.level) {
                    levels.push(meta.level.clone());
                }
                for tag in &meta.tags {
                    if !tags.iter().any(|t| fold_vi(t) == fold_vi(tag)) {
                        tags.push(tag.clone());
                    }
                }
            }
        }
        subjects.sort();
        grades.sort();
        levels.sort();
        tags.sort();
        let list_json = |items: &[String]| {
            items
                .iter()
                .map(|item| jstr(item))
                .collect::<Vec<_>>()
                .join(",")
        };
        format!(
            "{{\"ok\":true,\"matches\":[{}],\"subjects\":[{}],\"grades\":[{}],\"levels\":[{}],\"tags\":[{}]}}",
            rows.join(","),
            list_json(&subjects),
            list_json(&grades),
            list_json(&levels),
            list_json(&tags)
        )
    }

    /// Văn bản soạn đề của một bộ đề (để sửa/bổ sung đáp án ở mục 1).
    pub fn bank_exam_text_json(&self, id: &str, include_answers: bool) -> Result<String, String> {
        let inner = self.lock();
        let exam = inner
            .exams
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| "Không tìm thấy bộ đề này.".to_string())?;
        let meta = inner.meta.get(id).cloned().unwrap_or_default();
        Ok(format!(
            "{{\"ok\":true,\"title\":{},\"subject\":{},\"grade\":{},\"level\":{},\"tags\":[{}],\"text\":{},\"images\":[{}],\"missing_answers\":{}}}",
            jstr(&exam.title),
            jstr(&exam.subject),
            jstr(&exam.grade),
            jstr(&meta.level),
            meta.tags.iter().map(|t| jstr(t)).collect::<Vec<_>>().join(","),
            jstr(&exam_to_text(exam, include_answers)),
            exam.images
                .iter()
                .map(|img| format!(
                    "{{\"id\":{},\"mime\":{},\"data_b64\":{}}}",
                    jstr(&img.id),
                    jstr(&img.mime),
                    jstr(&img.data_b64)
                ))
                .collect::<Vec<_>>()
                .join(","),
            exam_missing_answers(exam)
        ))
    }

    // ---------- Lịch sử + cảnh báo ----------

    /// Lịch sử sử dụng gộp theo bộ đề và từng câu, kèm cảnh báo quá
    /// dễ/quá khó/dấu hiệu đáp án sai. `exam_id` trống = mọi bộ đề.
    pub fn bank_history_json(&self, exam_id: &str) -> String {
        let mut inner = self.lock();
        // Làm tươi thống kê ca đang chạy trước khi báo cáo.
        upsert_usage_locked(&mut inner);
        let mut exam_rows = Vec::new();
        // Gộp theo (exam_id, qid).
        #[derive(Default)]
        struct Agg {
            kind: String,
            text: String,
            sessions: usize,
            counted: usize,
            full: usize,
            partial: usize,
            wrong: usize,
            blank: usize,
            earned: i64,
            max_total: i64,
            distribution: Vec<(String, usize, bool)>,
            discrimination: Option<i64>,
            discrimination_weight: usize,
        }
        let mut by_exam: Vec<(String, Vec<UsageRecord>)> = Vec::new();
        for record in &inner.usage {
            if !exam_id.trim().is_empty() && record.exam_id != exam_id.trim() {
                continue;
            }
            if let Some((_, records)) = by_exam.iter_mut().find(|(id, _)| id == &record.exam_id) {
                records.push(record.clone());
            } else {
                by_exam.push((record.exam_id.clone(), vec![record.clone()]));
            }
        }
        // Bộ đề chưa từng dùng vẫn hiện (kèm cảnh báo tĩnh nếu có).
        for exam in &inner.exams {
            if !exam_id.trim().is_empty() && exam.id != exam_id.trim() {
                continue;
            }
            if !by_exam.iter().any(|(id, _)| id == &exam.id) {
                by_exam.push((exam.id.clone(), Vec::new()));
            }
        }
        for (id, records) in &by_exam {
            let exam = inner.exams.iter().find(|e| &e.id == id);
            let title = exam
                .map(|e| e.title.clone())
                .or_else(|| records.first().map(|r| r.exam_title.clone()))
                .unwrap_or_default();
            let mut aggs: Vec<(String, Agg)> = Vec::new();
            for record in records {
                for q in &record.questions {
                    let agg = if let Some((_, agg)) =
                        aggs.iter_mut().find(|(qid, _)| qid == &q.qid)
                    {
                        agg
                    } else {
                        aggs.push((
                            q.qid.clone(),
                            Agg {
                                kind: q.kind.clone(),
                                text: q.text.clone(),
                                ..Default::default()
                            },
                        ));
                        &mut aggs.last_mut().unwrap().1
                    };
                    agg.sessions += 1;
                    agg.counted += q.counted;
                    agg.full += q.full;
                    agg.partial += q.partial;
                    agg.wrong += q.wrong;
                    agg.blank += q.blank;
                    agg.earned += q.earned_milli;
                    agg.max_total += q.max_milli * q.counted as i64;
                    for (oid, count, correct) in &q.distribution {
                        if let Some(row) =
                            agg.distribution.iter_mut().find(|(mid, _, _)| mid == oid)
                        {
                            row.1 += count;
                            row.2 = *correct;
                        } else {
                            agg.distribution.push((oid.clone(), *count, *correct));
                        }
                    }
                    if let Some(disc) = q.discrimination_pct {
                        let weight = q.counted.max(1);
                        let current = agg.discrimination.unwrap_or(0);
                        agg.discrimination = Some(
                            (current * agg.discrimination_weight as i64
                                + disc * weight as i64)
                                / (agg.discrimination_weight + weight) as i64,
                        );
                        agg.discrimination_weight += weight;
                    }
                }
            }
            let static_warnings = exam.map(static_question_warnings).unwrap_or_default();
            let mut question_rows = Vec::new();
            let mut warning_count = 0usize;
            // Câu trong đề hiện tại nhưng chưa có lịch sử vẫn liệt kê.
            if let Some(exam) = exam {
                for q in &exam.questions {
                    if !aggs.iter().any(|(qid, _)| qid == &q.id) {
                        aggs.push((
                            q.id.clone(),
                            Agg {
                                kind: q.kind.code().to_string(),
                                text: q.text.chars().take(300).collect(),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            for (qid, agg) in &aggs {
                let avg_pct = if agg.max_total > 0 {
                    (agg.earned as f64 / agg.max_total as f64 * 1000.0).round() / 10.0
                } else {
                    0.0
                };
                let mut warnings = usage_warnings(
                    agg.counted,
                    agg.full,
                    agg.wrong,
                    agg.blank,
                    avg_pct,
                    &agg.distribution,
                    agg.discrimination,
                );
                for (wqid, warning) in &static_warnings {
                    if wqid == qid {
                        warnings.push(warning.clone());
                    }
                }
                warning_count += warnings
                    .iter()
                    .filter(|w| w.level != "info")
                    .count();
                question_rows.push(format!(
                    "{{\"qid\":{},\"kind\":{},\"text\":{},\"sessions\":{},\"counted\":{},\"full\":{},\"partial\":{},\"wrong\":{},\"blank\":{},\"avg_pct\":{},\"discrimination_pct\":{},\"distribution\":[{}],\"warnings\":[{}]}}",
                    jstr(qid),
                    jstr(&agg.kind),
                    jstr(&agg.text),
                    agg.sessions,
                    agg.counted,
                    agg.full,
                    agg.partial,
                    agg.wrong,
                    agg.blank,
                    avg_pct,
                    agg.discrimination
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    agg.distribution
                        .iter()
                        .map(|(oid, count, correct)| format!(
                            "{{\"id\":{},\"count\":{},\"is_correct\":{}}}",
                            jstr(oid),
                            count,
                            correct
                        ))
                        .collect::<Vec<_>>()
                        .join(","),
                    warnings
                        .iter()
                        .map(|w| format!(
                            "{{\"level\":{},\"code\":{},\"message\":{}}}",
                            jstr(w.level),
                            jstr(w.code),
                            jstr(&w.message)
                        ))
                        .collect::<Vec<_>>()
                        .join(",")
                ));
            }
            let sessions_json: Vec<String> = records
                .iter()
                .map(|r| {
                    format!(
                        "{{\"session_id\":{},\"class_name\":{},\"started_unix\":{},\"updated_unix\":{},\"roster_count\":{},\"counted_count\":{},\"state\":{}}}",
                        jstr(&r.session_id),
                        jstr(&r.class_name),
                        r.started_unix,
                        r.updated_unix,
                        r.roster_count,
                        r.counted_count,
                        jstr(&r.state)
                    )
                })
                .collect();
            let last_used = records.iter().map(|r| r.started_unix).max().unwrap_or(0);
            let total_counted: usize = records.iter().map(|r| r.counted_count).sum();
            exam_rows.push(format!(
                "{{\"exam_id\":{},\"title\":{},\"exists\":{},\"uses\":{},\"last_used_unix\":{},\"total_counted\":{},\"warning_count\":{},\"sessions\":[{}],\"questions\":[{}]}}",
                jstr(id),
                jstr(&title),
                exam.is_some(),
                records.len(),
                last_used,
                total_counted,
                warning_count,
                sessions_json.join(","),
                question_rows.join(",")
            ));
        }
        format!("{{\"ok\":true,\"exams\":[{}]}}", exam_rows.join(","))
    }

    // ---------- Xuất gói chia sẻ / sao lưu ----------

    /// Xuất gói chia sẻ một hoặc nhiều bộ đề cho máy giáo viên khác.
    /// Kèm đáp án thì bắt buộc mật khẩu (>= 8 ký tự) và toàn bộ gói được
    /// mã hóa; không kèm đáp án thì đáp án bị gỡ thật khỏi gói.
    pub fn export_share_package(
        &self,
        ids: &[String],
        include_answers: bool,
        password: &str,
    ) -> Result<Vec<u8>, String> {
        if ids.is_empty() {
            return Err("Thầy chọn ít nhất một bộ đề để xuất gói chia sẻ.".to_string());
        }
        if include_answers && password.chars().count() < 8 {
            return Err(
                "Gói kèm đáp án bắt buộc đặt mật khẩu từ 8 ký tự trở lên. Thầy đặt mật khẩu rồi gửi mật khẩu cho đồng nghiệp qua kênh riêng (không gửi cùng file gói)."
                    .to_string(),
            );
        }
        let inner = self.lock();
        let mut exams = Vec::new();
        for id in ids {
            let exam = inner
                .exams
                .iter()
                .find(|e| &e.id == id)
                .ok_or_else(|| "Có bộ đề đã chọn không còn tồn tại. Thầy tải lại danh sách.".to_string())?;
            if include_answers && exam_missing_answers(exam) > 0 {
                return Err(format!(
                    "Bộ đề “{}” còn câu thiếu đáp án (bản nháp không kèm đáp án) nên chưa xuất kèm đáp án được. Thầy bổ sung đáp án ở mục 1 rồi lưu thành bộ đề mới.",
                    exam.title
                ));
            }
            exams.push(PackageExam {
                exam: if include_answers {
                    exam.clone()
                } else {
                    strip_exam_answers(exam)
                },
                meta: inner.meta.get(id).cloned().unwrap_or_default(),
                has_answers: include_answers,
            });
        }
        let data = PackageData {
            kind: "share".to_string(),
            created_unix: now_unix(),
            encrypted: !password.is_empty(),
            exams,
            ..Default::default()
        };
        encode_package(&data, password)
    }

    /// Sao lưu toàn bộ: mọi bộ đề + nhãn, lịch sử sử dụng, ca thi hiện
    /// tại (kèm bài làm/điểm/vi phạm), bảng điểm CSV/XLSX và file thực
    /// hành đã thu. Mật khẩu không bắt buộc nhưng được khuyến nghị mạnh
    /// vì gói chứa đáp án và điểm học sinh.
    pub fn export_backup_package(&self, password: &str) -> Result<Vec<u8>, String> {
        // Bảng điểm lấy trước khi khóa lâu (export tự khóa).
        let scoreboard_csv = self.export_csv();
        let scoreboard_xlsx_b64 = base64_encode(&self.export_xlsx());
        let mut inner = self.lock();
        upsert_usage_locked(&mut inner);
        // Bài tự lưu mới nhất có thể chỉ nằm trong nhật ký tăng dần:
        // nén vào bản chụp đầy đủ trước khi đọc file ca đóng gói,
        // nếu không gói sao lưu sẽ thiếu bài vừa tự lưu.
        if let Some(session) = &inner.session {
            persist_session(&inner.data_dir, Some(session))?;
        }
        let session_text = std::fs::read_to_string(inner.data_dir.join(SESSION_FILE)).ok();
        let practical_files = collect_practical_files(&inner.data_dir)?;
        let data = PackageData {
            kind: "backup".to_string(),
            created_unix: now_unix(),
            encrypted: !password.is_empty(),
            exams: inner
                .exams
                .iter()
                .map(|exam| PackageExam {
                    has_answers: exam_missing_answers(exam) == 0,
                    meta: inner.meta.get(&exam.id).cloned().unwrap_or_default(),
                    exam: exam.clone(),
                })
                .collect(),
            usage: inner.usage.clone(),
            session_text,
            archived_session_texts: collect_archived_session_texts(&inner),
            scoreboard_csv: Some(scoreboard_csv),
            scoreboard_xlsx_b64: Some(scoreboard_xlsx_b64),
            practical_files,
        };
        encode_package(&data, password)
    }

    /// Kiểm tra gói trước khi nhập: giải mã/kiểm tra toàn vẹn, liệt kê
    /// bộ đề, đánh dấu trùng với ngân hàng hiện tại. Không ghi gì.
    /// Ca thi trong gói được đối chiếu với `current_room`: thiếu phòng
    /// thì báo sẽ gắn phòng hiện tại khi nhập; thuộc phòng khác thì
    /// cảnh báo và đánh dấu phải chọn gắn phòng hiện tại hay giữ
    /// nguyên (`session_room_choice` lúc nhập), không tự đổi lặng lẽ.
    pub fn import_package_preview_json(
        &self,
        bytes: &[u8],
        password: &str,
        current_room: &str,
    ) -> Result<String, String> {
        let data = decode_package(bytes, password)?;
        let inner = self.lock();
        let fingerprints: Vec<String> = inner.exams.iter().map(exam_fingerprint).collect();
        let rows: Vec<String> = data
            .exams
            .iter()
            .map(|item| {
                let duplicate = inner.exams.iter().any(|e| e.id == item.exam.id)
                    || fingerprints.contains(&exam_fingerprint(&item.exam));
                format!(
                    "{{\"id\":{},\"title\":{},\"subject\":{},\"grade\":{},\"level\":{},\"tags\":[{}],\"question_count\":{},\"has_answers\":{},\"missing_answers\":{},\"duplicate\":{}}}",
                    jstr(&item.exam.id),
                    jstr(&item.exam.title),
                    jstr(&item.exam.subject),
                    jstr(&item.exam.grade),
                    jstr(&item.meta.level),
                    item.meta
                        .tags
                        .iter()
                        .map(|t| jstr(t))
                        .collect::<Vec<_>>()
                        .join(","),
                    item.exam.questions.len(),
                    item.has_answers,
                    exam_missing_answers(&item.exam),
                    duplicate
                )
            })
            .collect();
        let session_summary = data
            .session_text
            .as_deref()
            .map(session_text_summary)
            .unwrap_or_default();
        let current_room = current_room.trim();
        let session_room = data
            .session_text
            .as_deref()
            .and_then(session_text_room)
            .unwrap_or_default();
        let (session_room_status, session_room_warning) = if data.session_text.is_none() {
            ("none", String::new())
        } else if session_room.is_empty() {
            (
                "missing",
                format!(
                    "Ca thi trong gói chưa có phòng; khi nhập sẽ gắn vào phòng hiện tại “{current_room}”."
                ),
            )
        } else if session_room == current_room {
            ("current", String::new())
        } else {
            (
                "foreign",
                format!(
                    "Ca thi trong gói thuộc phòng “{session_room}”, khác phòng hiện tại “{current_room}”. Thầy chọn gắn ca vào phòng hiện tại hoặc giữ nguyên phòng “{session_room}” trước khi nhập; chương trình không tự đổi phòng của ca."
                ),
            )
        };
        Ok(format!(
            "{{\"ok\":true,\"kind\":{},\"created_unix\":{},\"encrypted\":{},\"exams\":[{}],\"usage_sessions\":{},\"has_session\":{},\"session_summary\":{},\"session_room_name\":{},\"current_room_name\":{},\"session_room_status\":{},\"session_room_warning\":{},\"requires_session_room_choice\":{},\"has_scoreboard\":{},\"practical_files\":{},\"practical_bytes\":{}}}",
            jstr(&data.kind),
            data.created_unix,
            data.encrypted,
            rows.join(","),
            data.usage.len(),
            data.session_text.is_some(),
            jstr(&session_summary),
            jstr(&session_room),
            jstr(current_room),
            jstr(session_room_status),
            jstr(&session_room_warning),
            session_room_status == "foreign",
            data.scoreboard_csv.is_some(),
            data.practical_files.len(),
            data.practical_files.iter().map(|(_, b)| b.len()).sum::<usize>()
        ))
    }

    /// Nhập gói chia sẻ hoặc khôi phục gói sao lưu.
    /// - `mode="merge"`: thêm bộ đề mới (trùng thì bỏ qua, hoặc nhập
    ///   thành bản sao mã mới khi `import_duplicates`), hợp nhất lịch
    ///   sử; ca thi trong gói sao lưu chỉ khôi phục khi hiện không có ca
    ///   chưa kết thúc.
    /// - `mode="replace"` (chỉ gói sao lưu): thay toàn bộ ngân hàng đề,
    ///   lịch sử, ca thi và file thực hành; tự sao lưu trạng thái hiện
    ///   tại vào server_data trước khi thay.
    /// Đang có ca chưa kết thúc thì từ chối khôi phục ca/thay toàn bộ để
    /// không mất bài học sinh đang làm.
    /// Phòng của ca trong gói (cả hợp nhất lẫn thay thế): thiếu phòng
    /// thì gắn ngay `current_room` lúc nhập; thuộc phòng khác thì
    /// `session_room_choice` phải là `"current"` (gắn phòng hiện tại)
    /// hoặc `"keep"` (giữ nguyên phòng của ca) — chưa chọn thì từ chối
    /// trước khi ghi bất cứ thứ gì, không tự đổi phòng lặng lẽ.
    pub fn import_package(
        &self,
        bytes: &[u8],
        password: &str,
        mode: &str,
        import_duplicates: bool,
        current_room: &str,
        session_room_choice: &str,
    ) -> Result<String, String> {
        let mut data = decode_package(bytes, password)?;
        let (resolved_session_text, session_room_note) = resolve_import_session_room(
            data.session_text.as_deref(),
            current_room,
            session_room_choice,
        )?;
        data.session_text = resolved_session_text;
        if mode != "merge" && mode != "replace" {
            return Err("Cách nhập không hợp lệ (merge/replace).".to_string());
        }
        if mode == "replace" && data.kind != "backup" {
            return Err(
                "Chỉ gói sao lưu toàn bộ (.qlpmbk) mới khôi phục thay thế được; gói chia sẻ (.qlpmde) chỉ nhập thêm vào ngân hàng."
                    .to_string(),
            );
        }
        let mut inner = self.lock();
        let active_session = inner
            .session
            .as_ref()
            .map(|s| s.state != SessionState::Finished)
            .unwrap_or(false);
        if active_session && (mode == "replace" || data.session_text.is_some()) {
            return Err(
                "Đang có ca kiểm tra chưa kết thúc nên chưa khôi phục ca thi/thay toàn bộ được (tránh mất bài học sinh). Thầy kết thúc ca hiện tại rồi khôi phục lại; nhập thêm bộ đề từ gói chia sẻ vẫn làm được."
                    .to_string(),
            );
        }

        if mode == "replace" {
            return self.restore_replace_locked(
                &mut inner,
                &data,
                password,
                session_room_note.as_deref(),
            );
        }

        // Merge: thêm đề mới.
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let mut imported_titles: Vec<String> = Vec::new();
        let existing_fingerprints: Vec<String> =
            inner.exams.iter().map(exam_fingerprint).collect();
        for item in &data.exams {
            let duplicate = inner.exams.iter().any(|e| e.id == item.exam.id)
                || existing_fingerprints.contains(&exam_fingerprint(&item.exam));
            if duplicate && !import_duplicates {
                skipped += 1;
                continue;
            }
            let mut exam = item.exam.clone();
            if inner.exams.iter().any(|e| e.id == exam.id) {
                exam.id = new_id("exam");
            }
            let mut meta = item.meta.clone();
            if meta.origin.is_empty() {
                meta.origin = if item.has_answers {
                    "Nhập từ gói chia sẻ của đồng nghiệp".to_string()
                } else {
                    "Nhập từ gói chia sẻ không kèm đáp án — cần bổ sung đáp án trước khi phát thi"
                        .to_string()
                };
            }
            if !item.has_answers
                && !meta.tags.iter().any(|t| fold_vi(t) == "chua co dap an")
            {
                meta.tags.push("chưa có đáp án".to_string());
            }
            meta.updated_unix = now_unix();
            if meta.created_unix == 0 {
                meta.created_unix = meta.updated_unix;
            }
            let path = inner
                .data_dir
                .join(EXAMS_DIR)
                .join(format!("{}.exam", exam.id));
            atomic_write(&path, serialize_exam(&exam).as_bytes())?;
            persist_meta(&inner.data_dir, &exam.id, &meta)?;
            imported_titles.push(exam.title.clone());
            inner.meta.insert(exam.id.clone(), meta);
            inner.exams.push(exam);
            imported += 1;
        }
        // Hợp nhất lịch sử theo session_id (bản trong gói không ghi đè
        // bản hiện có cùng ca).
        let mut usage_added = 0usize;
        for record in &data.usage {
            if !inner
                .usage
                .iter()
                .any(|r| r.session_id == record.session_id)
            {
                inner.usage.push(record.clone());
                usage_added += 1;
            }
        }
        if usage_added > 0 {
            persist_usage(&inner.data_dir, &inner.usage)?;
        }
        // Khôi phục ca thi + file thực hành khi không có ca đang chạy.
        let mut session_restored = false;
        if let Some(session_text) = &data.session_text {
            for (relative, bytes) in &data.practical_files {
                let path = inner.data_dir.join(relative);
                atomic_write(&path, bytes)?;
            }
            // Nhật ký tự lưu thuộc ca trước khi khôi phục: chuyển
            // sang tên phụ TRƯỚC khi ghi file ca mới, để mất điện
            // giữa chừng cũng không phát lại bài của ca cũ lên ca vừa
            // khôi phục (kể cả khi trùng mã ca nhưng mốc thấp hơn).
            // Khôi phục xong mới xóa bản phụ; xóa lỗi chỉ còn file
            // phụ vô hại trong server_data.
            let journal_path = session_journal_path(&inner.data_dir);
            let journal_aside = inner.data_dir.join(format!(
                "exam_session_journal_before_restore_{}.txt",
                now_unix()
            ));
            let journal_moved = if journal_path.exists() {
                std::fs::rename(&journal_path, &journal_aside).map_err(|e| {
                    format!(
                        "Chưa khôi phục ca thi vì không chuyển được nhật ký tự lưu cũ sang tên phụ: {e}"
                    )
                })?;
                true
            } else {
                false
            };
            atomic_write(
                &inner.data_dir.join(SESSION_FILE),
                session_text.as_bytes(),
            )?;
            inner.session = load_session(&inner.data_dir.join(SESSION_FILE), &inner.exams);
            session_restored = inner.session.is_some();
            if !session_restored {
                return Err(
                    "Đã nhập bộ đề nhưng ca thi trong gói không khôi phục được (dữ liệu ca hỏng). Bộ đề đã nhập vẫn giữ nguyên."
                        .to_string(),
                );
            }
            if journal_moved {
                let _ = std::fs::remove_file(&journal_aside);
            }
        }
        write_archived_session_texts(&inner.data_dir,&data.archived_session_texts)?;
        inner.archived_sessions=load_archived_sessions(&inner.data_dir,&inner.exams);
        if let Some(active)=&inner.session { let id=active.id.clone(); inner.archived_sessions.retain(|x|x.id!=id); }
        Ok(format!(
            "Đã nhập {imported} bộ đề{}; bỏ qua {skipped} bộ đề trùng; thêm {usage_added} ca vào lịch sử{}.",
            if imported_titles.is_empty() {
                String::new()
            } else {
                format!(" ({})", imported_titles.join(", "))
            },
            if session_restored {
                "; đã khôi phục ca thi và bảng điểm trong gói"
            } else {
                ""
            }
        ) + session_room_note
            .as_deref()
            .map(|note| format!(" {note}"))
            .unwrap_or_default()
            .as_str())
    }

    fn restore_replace_locked(
        &self,
        inner: &mut Inner,
        data: &PackageData,
        password: &str,
        session_room_note: Option<&str>,
    ) -> Result<String, String> {
        // Nén nhật ký tự lưu vào bản chụp trước: bản an toàn và bản
        // hoàn nguyên khi lỗi đều đọc file ca, không được thiếu bài
        // chỉ nằm trong nhật ký; đồng thời nhật ký rỗng trong suốt
        // quá trình hoán đổi nên không phát lại lên ca đã khôi phục.
        if let Some(session) = &inner.session {
            persist_session(&inner.data_dir, Some(session)).map_err(|e| {
                format!("Chưa khôi phục vì không nén được nhật ký tự lưu vào file ca hiện tại: {e}")
            })?;
            // persist_session coi xóa nhật ký lỗi là không nghiêm
            // trọng (mốc trong bản chụp bảo vệ); riêng khôi phục thay
            // thế phải chắc chắn nhật ký đã rỗng trước khi hoán đổi
            // file ca, nếu không mất điện giữa hoán đổi có thể phát
            // lại nhật ký ca cũ lên ca đã khôi phục.
            clear_session_journal(&inner.data_dir).map_err(|e| {
                format!("Chưa khôi phục vì không xóa được nhật ký tự lưu đã nén: {e}")
            })?;
        }
        // Tự sao lưu trạng thái hiện tại trước khi thay (cùng mật khẩu
        // với gói khôi phục nếu có; nếu không, file nằm trong server_data
        // cùng mức bảo vệ như dữ liệu hiện tại).
        let current = PackageData {
            kind: "backup".to_string(),
            created_unix: now_unix(),
            encrypted: !password.is_empty(),
            exams: inner
                .exams
                .iter()
                .map(|exam| PackageExam {
                    has_answers: exam_missing_answers(exam) == 0,
                    meta: inner.meta.get(&exam.id).cloned().unwrap_or_default(),
                    exam: exam.clone(),
                })
                .collect(),
            usage: inner.usage.clone(),
            session_text: std::fs::read_to_string(inner.data_dir.join(SESSION_FILE)).ok(),
            archived_session_texts: collect_archived_session_texts(inner),
            scoreboard_csv: None,
            scoreboard_xlsx_b64: None,
            practical_files: collect_practical_files(&inner.data_dir).unwrap_or_default(),
        };
        let safety_name = format!(
            "exam_bank_before_restore_{}.qlpmbk",
            now_unix()
        );
        let safety_password = if password.chars().count() >= 8 {
            password
        } else {
            ""
        };
        // Bản an toàn là điều kiện tiên quyết: không ghi được thì dừng
        // trước khi chạm vào dữ liệu hiện tại (trước đây lỗi bị nuốt).
        let safety_bytes = encode_package(&current, safety_password).map_err(|e| {
            format!("Chưa khôi phục vì không tạo được bản sao lưu an toàn trạng thái hiện tại: {e}")
        })?;
        atomic_write(&inner.data_dir.join(&safety_name), &safety_bytes).map_err(|e| {
            format!("Chưa khôi phục vì không ghi được bản sao lưu an toàn {safety_name}: {e}")
        })?;

        // Chuẩn bị trọn vẹn trong thư mục tạm (đề + file thực hành)
        // trước khi hoán đổi bất cứ thứ gì đang dùng.
        let stamp = now_unix();
        let staging = inner
            .data_dir
            .join(format!("exams_restore_staging_{stamp}"));
        let practical_staging = inner
            .data_dir
            .join(format!("exam_practical_restore_staging_{stamp}"));
        let sessions_staging = inner
            .data_dir
            .join(format!("exam_sessions_restore_staging_{stamp}"));
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_dir_all(&practical_staging);
        let _ = std::fs::remove_dir_all(&sessions_staging);
        std::fs::create_dir_all(&staging)
            .map_err(|e| format!("Không tạo được thư mục khôi phục tạm: {e}"))?;
        let write_result = (|| -> Result<(), String> {
            for item in &data.exams {
                atomic_write(
                    &staging.join(format!("{}.exam", item.exam.id)),
                    serialize_exam(&item.exam).as_bytes(),
                )?;
                atomic_write(
                    &staging.join(format!("{}.meta", item.exam.id)),
                    serialize_meta(&item.meta).as_bytes(),
                )?;
            }
            std::fs::create_dir_all(&sessions_staging)
                .map_err(|e| format!("Không tạo được thư mục ca thi khôi phục tạm: {e}"))?;
            for text in &data.archived_session_texts {
                if let Some(id)=session_text_id(text) {
                    atomic_write(&sessions_staging.join(format!("{}.session",id.chars().map(|c|if c.is_ascii_alphanumeric()||c=='-'||c=='_'{c}else{'_'}).collect::<String>())),text.as_bytes())?;
                }
            }
            std::fs::create_dir_all(&sessions_staging)
                .map_err(|e| format!("Không tạo được thư mục ca thi khôi phục tạm: {e}"))?;
            for text in &data.archived_session_texts {
                if let Some(id)=session_text_id(text) {
                    atomic_write(&sessions_staging.join(format!("{}.session",id.chars().map(|c|if c.is_ascii_alphanumeric()||c=='-'||c=='_'{c}else{'_'}).collect::<String>())),text.as_bytes())?;
                }
            }
            for (relative, bytes) in &data.practical_files {
                // relative = exam_practical/... -> ghi vào staging tương ứng
                let suffix = relative
                    .strip_prefix("exam_practical/")
                    .ok_or_else(|| format!("Đường dẫn file thực hành không hợp lệ: {relative}"))?;
                atomic_write(&practical_staging.join(suffix), bytes)?;
            }
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = std::fs::remove_dir_all(&staging);
            let _ = std::fs::remove_dir_all(&practical_staging);
            let _ = std::fs::remove_dir_all(&sessions_staging);
            return Err(format!(
                "Khôi phục bị dừng trước khi thay dữ liệu hiện tại: {e}"
            ));
        }
        // Giữ bản cũ của lịch sử/ca trong bộ nhớ để hoàn nguyên nếu
        // bước hoán đổi sau đó lỗi.
        let old_usage_text = std::fs::read_to_string(inner.data_dir.join(USAGE_FILE)).ok();
        let old_session_text =
            std::fs::read_to_string(inner.data_dir.join(SESSION_FILE)).ok();
        let exams_dir = inner.data_dir.join(EXAMS_DIR);
        let old_dir = inner
            .data_dir
            .join(format!("exams_before_restore_{stamp}"));
        let practical_root = inner.data_dir.join("exam_practical");
        let practical_old = inner
            .data_dir
            .join(format!("exam_practical_before_restore_{stamp}"));
        let sessions_dir = inner.data_dir.join(SESSIONS_DIR);
        let sessions_old = inner
            .data_dir
            .join(format!("exam_sessions_before_restore_{stamp}"));
        let swap_result = (|| -> Result<(), String> {
            if exams_dir.exists() {
                std::fs::rename(&exams_dir, &old_dir)
                    .map_err(|e| format!("Không đổi được thư mục ngân hàng đề hiện tại: {e}"))?;
            }
            std::fs::rename(&staging, &exams_dir)
                .map_err(|e| format!("Không đưa ngân hàng đề đã khôi phục vào vị trí: {e}"))?;
            if practical_root.exists() {
                std::fs::rename(&practical_root, &practical_old)
                    .map_err(|e| format!("Không đổi được thư mục thực hành hiện tại: {e}"))?;
            }
            if practical_staging.exists() {
                std::fs::rename(&practical_staging, &practical_root).map_err(|e| {
                    format!("Không đưa file thực hành đã khôi phục vào vị trí: {e}")
                })?;
            }
            if sessions_dir.exists() {
                std::fs::rename(&sessions_dir, &sessions_old)
                    .map_err(|e| format!("Không đổi được thư mục ca thi hiện tại: {e}"))?;
            }
            std::fs::rename(&sessions_staging, &sessions_dir)
                .map_err(|e| format!("Không đưa ca thi đã khôi phục vào vị trí: {e}"))?;
            persist_usage(&inner.data_dir, &data.usage)?;
            match &data.session_text {
                Some(text) => atomic_write(&inner.data_dir.join(SESSION_FILE), text.as_bytes()),
                None => match std::fs::remove_file(inner.data_dir.join(SESSION_FILE)) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(format!("Không xóa được file ca thi cũ: {e}")),
                },
            }
        })();
        if let Err(e) = swap_result {
            // Hoàn nguyên toàn bộ về trạng thái trước khôi phục.
            let _ = std::fs::remove_dir_all(&exams_dir);
            if old_dir.exists() {
                let _ = std::fs::rename(&old_dir, &exams_dir);
            }
            let _ = std::fs::remove_dir_all(&practical_root);
            if practical_old.exists() {
                let _ = std::fs::rename(&practical_old, &practical_root);
            }
            let _ = std::fs::remove_dir_all(&sessions_dir);
            if sessions_old.exists() {
                let _ = std::fs::rename(&sessions_old, &sessions_dir);
            }
            match &old_usage_text {
                Some(text) => {
                    let _ = atomic_write(&inner.data_dir.join(USAGE_FILE), text.as_bytes());
                }
                None => {
                    let _ = std::fs::remove_file(inner.data_dir.join(USAGE_FILE));
                }
            }
            match &old_session_text {
                Some(text) => {
                    let _ = atomic_write(&inner.data_dir.join(SESSION_FILE), text.as_bytes());
                }
                None => {
                    let _ = std::fs::remove_file(inner.data_dir.join(SESSION_FILE));
                }
            }
            let _ = std::fs::remove_dir_all(&staging);
            let _ = std::fs::remove_dir_all(&practical_staging);
            let _ = std::fs::remove_dir_all(&sessions_staging);
            return Err(format!(
                "Khôi phục lỗi giữa chừng ({e}); đã hoàn nguyên dữ liệu trước khôi phục, bản an toàn giữ tại server_data\\{safety_name}."
            ));
        }
        // Hoán đổi xong: nhật ký của ca cũ (nếu còn sót) không được
        // phát lại lên ca vừa khôi phục khi nạp/khởi động lại.
        clear_session_journal(&inner.data_dir).map_err(|e| {
            format!(
                "Đã khôi phục dữ liệu nhưng không xóa được nhật ký tự lưu cũ ({e}); thầy khởi động lại chương trình và kiểm tra ca thi trước khi dùng tiếp."
            )
        })?;
        inner.exams = data.exams.iter().map(|item| item.exam.clone()).collect();
        inner.meta = data
            .exams
            .iter()
            .map(|item| (item.exam.id.clone(), item.meta.clone()))
            .collect();
        inner.usage = data.usage.clone();
        inner.session = load_session(&inner.data_dir.join(SESSION_FILE), &inner.exams);
        if let Some(active)=&inner.session { persist_archived_session(&inner.data_dir,active)?; }
        inner.archived_sessions=load_archived_sessions(&inner.data_dir,&inner.exams);
        if let Some(active)=&inner.session { let id=active.id.clone(); inner.archived_sessions.retain(|x|x.id!=id); }
        Ok(format!(
            "Đã khôi phục toàn bộ: {} bộ đề, {} ca trong lịch sử{}{}. Bản trước khi khôi phục được giữ tại server_data\\{} (và thư mục exams_before_restore_*), thầy kiểm tra xong có thể xóa.",
            data.exams.len(),
            data.usage.len(),
            if data.session_text.is_some() {
                ", ca thi và bảng điểm trong gói"
            } else {
                ""
            },
            session_room_note
                .map(|note| format!("; {}", note.trim_end_matches('.')))
                .unwrap_or_default(),
            safety_name
        ))
    }
}

fn session_text_summary(text: &str) -> String {
    for line in text.lines() {
        let f: Vec<String> = line.split('\t').map(unesc).collect();
        if f.first().map(|s| s.as_str()) == Some("session") && f.len() >= 10 {
            return format!(
                "Ca lớp {} ({} phút, trạng thái {})",
                f[3], f[4], f[9]
            );
        }
    }
    "Có ca thi trong gói".to_string()
}

/// Phòng của ca trong `session_text` đóng gói: cột 12 của dòng
/// `session` (file ca cũ thiếu cột này trả chuỗi rỗng). `None` khi
/// không đọc được dòng `session` hợp lệ.
fn session_text_room(text: &str) -> Option<String> {
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.first() == Some(&"session") && fields.len() >= 10 {
            return Some(
                fields
                    .get(12)
                    .map(|room| unesc(room).trim().to_string())
                    .unwrap_or_default(),
            );
        }
    }
    None
}

/// Viết lại cột phòng của dòng `session`, giữ nguyên mọi dòng/cột còn
/// lại. File ca cũ thiếu cột phòng/cờ chờ thu được bổ sung đủ cột để
/// bản đã gắn phòng đọc lại được như ca mới.
fn rewrite_session_text_room(text: &str, room: &str) -> Result<String, String> {
    let mut rewritten = false;
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut fields: Vec<String> = line.split('\t').map(str::to_string).collect();
        if !rewritten && fields.first().map(String::as_str) == Some("session") {
            if fields.len() < 10 {
                return Err(
                    "Ca thi trong gói không đọc được (dòng session thiếu cột) nên chưa nhập được."
                        .to_string(),
                );
            }
            while fields.len() < 13 {
                fields.push(String::new());
            }
            fields[12] = esc(room);
            if fields.len() < 14 {
                fields.push("0".to_string());
            }
            rewritten = true;
            lines.push(fields.join("\t"));
        } else {
            lines.push(line.to_string());
        }
    }
    if !rewritten {
        return Err(
            "Ca thi trong gói không đọc được (thiếu dòng session) nên chưa nhập được.".to_string(),
        );
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// Quyết định phòng của ca sắp nhập TRƯỚC khi ghi dữ liệu nào: thiếu
/// phòng thì gắn phòng hiện tại; phòng khác thì bắt buộc có lựa chọn
/// rõ ràng của giáo viên. Trả về session_text sẽ ghi và câu thông báo
/// kèm kết quả nhập (nếu có thay đổi/giữ nguyên cần nói rõ).
fn resolve_import_session_room(
    session_text: Option<&str>,
    current_room: &str,
    session_room_choice: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let choice = session_room_choice.trim();
    if !matches!(choice, "" | "current" | "keep") {
        return Err(
            "Lựa chọn phòng cho ca thi trong gói không hợp lệ (current/keep).".to_string(),
        );
    }
    let Some(text) = session_text else {
        return Ok((None, None));
    };
    let session_room = session_text_room(text).ok_or_else(|| {
        "Ca thi trong gói không đọc được (thiếu dòng session) nên chưa nhập được.".to_string()
    })?;
    let current_room = current_room.trim();
    if session_room.is_empty() {
        if current_room.is_empty() {
            return Err(
                "Ca thi trong gói chưa có phòng và chương trình chưa xác định được phòng hiện tại để gắn. Thầy chọn phòng đang giám sát rồi nhập lại."
                    .to_string(),
            );
        }
        return Ok((
            Some(rewrite_session_text_room(text, current_room)?),
            Some(format!(
                "Ca thi trong gói chưa có phòng nên đã gắn vào phòng hiện tại “{current_room}”."
            )),
        ));
    }
    if session_room == current_room {
        return Ok((Some(text.to_string()), None));
    }
    match choice {
        "current" => Ok((
            Some(rewrite_session_text_room(text, current_room)?),
            Some(format!(
                "Đã gắn ca thi từ phòng “{session_room}” vào phòng hiện tại “{current_room}” theo lựa chọn của thầy."
            )),
        )),
        "keep" => Ok((
            Some(text.to_string()),
            Some(format!(
                "Đã giữ nguyên ca thi thuộc phòng “{session_room}” theo lựa chọn của thầy; ca này chỉ điều khiển được khi thầy chuyển sang đúng phòng đó."
            )),
        )),
        _ => Err(format!(
            "Ca thi trong gói thuộc phòng “{session_room}”, khác phòng hiện tại “{current_room}”. Thầy bấm Kiểm tra gói và chọn gắn ca vào phòng hiện tại hoặc giữ nguyên phòng “{session_room}” rồi nhập lại; chương trình không tự đổi phòng của ca."
        )),
    }
}
