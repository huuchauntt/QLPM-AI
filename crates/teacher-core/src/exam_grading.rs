// ---------- Đợt 3 Phương án 1: tải bài, phiếu chấm, nhập điểm ----------
// Gói bài làm ZIP + phiếu chấm Excel chấm offline + tải phiếu đã chấm
// lên tổng hợp + chấm tự luận hàng loạt trên app. Mọi điểm nhập vào đều
// kiểm tra trọn gói trước khi áp dụng (sai một dòng là không áp dòng
// nào), ghi lịch sử cũ -> mới vào nhật ký sự kiện của học sinh.

const GRADING_SHEET_MARKER: &str = "QLPM-AI_PHIEU_CHAM_V1";
const GRADING_HEADERS: [&str; 13] = [
    "STT",
    "Mã học sinh",
    "Họ tên",
    "Trạng thái",
    "Điểm tự động",
    "Loại mục chấm",
    "Mã mục",
    "Nội dung câu / tiêu chí",
    "Bài làm của học sinh",
    "Hướng dẫn chấm / biểu điểm",
    "Điểm tối đa",
    "Điểm chấm",
    "Nhận xét",
];

enum XlsxCell {
    Text(String),
    Num(String),
    Empty,
}

fn build_xlsx_generic(sheet_name: &str, rows: &[Vec<XlsxCell>]) -> Vec<u8> {
    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         <sheetData>",
    );
    for (row_idx, row) in rows.iter().enumerate() {
        let r = row_idx + 1;
        sheet.push_str(&format!("<row r=\"{r}\">"));
        for (col, cell) in row.iter().enumerate() {
            let reference = format!("{}{r}", column_name(col));
            match cell {
                XlsxCell::Num(value) => {
                    sheet.push_str(&format!("<c r=\"{reference}\"><v>{value}</v></c>"))
                }
                XlsxCell::Empty => sheet.push_str(&format!("<c r=\"{reference}\"/>")),
                XlsxCell::Text(text) if text.is_empty() => {
                    sheet.push_str(&format!("<c r=\"{reference}\"/>"))
                }
                XlsxCell::Text(text) => sheet.push_str(&format!(
                    "<c r=\"{reference}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_escape(text)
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
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <sheets><sheet name=\"{}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        xml_escape(sheet_name)
    );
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

fn student_status_label(session: &Session, student: &StudentState) -> &'static str {
    if student.attendance_status == "exempt" {
        "Miễn thi"
    } else if student.attendance_status == "absent" {
        "Vắng"
    } else if student.submitted {
        "Đã nộp"
    } else {
        let _ = session;
        "Chưa nộp"
    }
}

fn grading_sheet_rows(session: &Session) -> Vec<Vec<XlsxCell>> {
    let mut rows: Vec<Vec<XlsxCell>> = Vec::new();
    rows.push(vec![
        XlsxCell::Text(GRADING_SHEET_MARKER.to_string()),
        XlsxCell::Text(session.id.clone()),
        XlsxCell::Text(session.class_name.clone()),
        XlsxCell::Text(session.exam.title.clone()),
        XlsxCell::Text(session.room_name.clone()),
        XlsxCell::Text(
            "Chỉ sửa cột Điểm chấm và Nhận xét. Để trống Điểm chấm = giữ nguyên điểm cũ; nhập - = xóa điểm đã chấm (về chờ chấm). Không đổi Mã học sinh, Mã mục hay dòng đầu."
                .to_string(),
        ),
    ]);
    rows.push(
        GRADING_HEADERS
            .iter()
            .map(|h| XlsxCell::Text(h.to_string()))
            .collect(),
    );
    let essay_questions: Vec<&qlpm_common::exam::Question> = session
        .exam
        .questions
        .iter()
        .filter(|q| matches!(q.kind, Kind::Essay))
        .collect();
    for (idx, student) in session.roster.iter().enumerate() {
        let g = grade_student(session, student);
        let status = student_status_label(session, student);
        let base = |kind: &str,
                    item_id: &str,
                    content: &str,
                    answer: &str,
                    guide: &str,
                    max_milli: Option<i64>,
                    scored: Option<(i64, &str)>|
         -> Vec<XlsxCell> {
            vec![
                XlsxCell::Num((idx + 1).to_string()),
                XlsxCell::Text(student.student_id.clone()),
                XlsxCell::Text(student.name.clone()),
                XlsxCell::Text(status.to_string()),
                XlsxCell::Num(milli_json(g.auto_milli)),
                XlsxCell::Text(kind.to_string()),
                XlsxCell::Text(item_id.to_string()),
                XlsxCell::Text(content.to_string()),
                XlsxCell::Text(answer.to_string()),
                XlsxCell::Text(guide.to_string()),
                max_milli.map(|m| XlsxCell::Num(milli_json(m))).unwrap_or(XlsxCell::Empty),
                scored
                    .map(|(p, _)| XlsxCell::Num(milli_json(p)))
                    .unwrap_or(XlsxCell::Empty),
                XlsxCell::Text(scored.map(|(_, c)| c.to_string()).unwrap_or_default()),
            ]
        };
        if student.is_absent_or_exempt() {
            rows.push(base(
                "Trạng thái",
                "",
                status,
                "",
                "Học sinh vắng/miễn thi: giữ nguyên dòng, không nhập điểm.",
                None,
                None,
            ));
            continue;
        }
        let mut any = false;
        for question in &essay_questions {
            any = true;
            let answer = student
                .answers
                .iter()
                .find(|a| a.qid == question.id)
                .map(|a| a.text.as_str())
                .unwrap_or("");
            let guide = question.correct.first().map(|s| s.as_str()).unwrap_or("");
            rows.push(base(
                "Tự luận",
                &question.id,
                &question.text,
                if answer.trim().is_empty() { "(bỏ trống)" } else { answer },
                guide,
                Some(question.points_milli),
                student.essay_score(&question.id),
            ));
        }
        if session.practical.enabled {
            for criterion in &session.practical.criteria {
                any = true;
                let files: Vec<&str> = student
                    .practical_files
                    .iter()
                    .map(|f| f.relative_path.as_str())
                    .collect();
                let answer = if files.is_empty() {
                    format!("(chưa có file đã thu; trạng thái {})", student.practical_status)
                } else {
                    files.join(", ")
                };
                let guide = format!(
                    "Tiêu chí thực hành, tối đa {} điểm. Điểm kiểm tra tự động chỉ là gợi ý trong app.",
                    milli_json(criterion.max_milli)
                );
                rows.push(base(
                    "Thực hành",
                    &criterion.id,
                    &criterion.label,
                    &answer,
                    &guide,
                    Some(criterion.max_milli),
                    student.practical_score(&criterion.id),
                ));
            }
        }
        if !any {
            rows.push(base(
                "Không có mục chấm tay",
                "",
                "Đề không có câu tự luận/tiêu chí thực hành.",
                "",
                "",
                None,
                None,
            ));
        }
    }
    rows
}

fn safe_zip_segment(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    let out = out.trim().trim_matches('.').trim().to_string();
    if out.is_empty() {
        "khong-ten".to_string()
    } else {
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GradingImportAction {
    /// Ô điểm để trống: giữ nguyên điểm/nhận xét cũ trong app.
    Keep,
    /// Nhập số: đặt điểm mới.
    Set,
    /// Nhập "-": xóa điểm đã chấm, mục trở lại chờ chấm.
    Clear,
}

struct GradingImportItem {
    student_id: String,
    kind: String,
    item_id: String,
    action: GradingImportAction,
    points_milli: Option<i64>,
    comment: String,
}

fn parse_score_milli(raw: &str) -> Option<i64> {
    let text = raw.trim().replace(',', ".");
    if text.is_empty() {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    if !value.is_finite() || value < 0.0 || value > 1000.0 {
        return None;
    }
    Some((value * 1000.0).round() as i64)
}

/// Phân tích + kiểm tra trọn phiếu chấm tải lên đối chiếu ca hiện tại.
/// Trả danh sách mục sẽ áp dụng; bất kỳ dòng nào sai là lỗi toàn phiếu.
fn parse_grading_import(
    session: &Session,
    bytes: &[u8],
) -> Result<Vec<GradingImportItem>, String> {
    let rows = qlpm_common::practical::read_xlsx_first_sheet_rows(bytes)
        .map_err(|e| format!("Không đọc được phiếu chấm Excel: {e}"))?;
    let cell = |row: &[String], col: usize| -> String {
        row.get(col).cloned().unwrap_or_default().trim().to_string()
    };
    let Some(meta) = rows.first() else {
        return Err("Phiếu chấm Excel trống.".into());
    };
    if cell(meta, 0) != GRADING_SHEET_MARKER {
        return Err(
            "File này không phải phiếu chấm do QLPM-AI xuất ra (thiếu dấu hiệu dòng đầu).".into(),
        );
    }
    if cell(meta, 1) != session.id {
        return Err(format!(
            "Phiếu chấm thuộc ca/lớp khác ({} - {}), ca đang mở là {} - {}. Đã chặn để không tổng hợp nhầm lớp.",
            cell(meta, 2),
            cell(meta, 3),
            session.class_name,
            session.exam.title
        ));
    }
    let mut items = Vec::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    for (row_idx, row) in rows.iter().enumerate().skip(2) {
        let student_id = cell(row, 1);
        let kind = cell(row, 5);
        let item_id = cell(row, 6);
        let score_raw = cell(row, 11);
        let comment = cell(row, 12);
        if student_id.is_empty() && kind.is_empty() && item_id.is_empty() && score_raw.is_empty() {
            continue;
        }
        let line = row_idx + 1;
        let matches: Vec<&StudentState> = session
            .roster
            .iter()
            .filter(|s| s.student_id == student_id)
            .collect();
        if matches.len() != 1 {
            return Err(format!(
                "Dòng {line}: mã học sinh '{student_id}' không khớp duy nhất một học sinh trong ca này."
            ));
        }
        let student = matches[0];
        if kind == "Trạng thái" || kind == "Không có mục chấm tay" {
            if !score_raw.is_empty() {
                return Err(format!(
                    "Dòng {line}: {} ({}) là {} nên không nhập điểm vào dòng này.",
                    student.name,
                    student_id,
                    student_status_label(session, student)
                ));
            }
            continue;
        }
        if student.is_absent_or_exempt() {
            return Err(format!(
                "Dòng {line}: {} ({}) đang Vắng/Miễn thi, không tổng hợp điểm từ phiếu.",
                student.name, student_id
            ));
        }
        let max_milli = if kind == "Tự luận" {
            session
                .exam
                .questions
                .iter()
                .find(|q| q.id == item_id && matches!(q.kind, Kind::Essay))
                .map(|q| q.points_milli)
        } else if kind == "Thực hành" {
            session
                .practical
                .criteria
                .iter()
                .find(|c| c.id == item_id)
                .map(|c| c.max_milli)
        } else {
            None
        };
        let Some(max_milli) = max_milli else {
            return Err(format!(
                "Dòng {line}: mục chấm '{kind} / {item_id}' không có trong đề/ca này."
            ));
        };
        if !seen.insert((student_id.clone(), kind.clone(), item_id.clone())) {
            return Err(format!(
                "Dòng {line}: mục {item_id} của {} bị lặp trong phiếu.",
                student.name
            ));
        }
        // Quy tắc cột Điểm chấm, ghi ngay trên phiếu và bảng xem trước:
        // để trống = giữ nguyên điểm cũ; "-" = xóa điểm đã chấm;
        // số = đặt điểm mới. Nhận xét ở dòng giữ nguyên không ghi đè.
        let (action, points_milli) = if score_raw.is_empty() {
            (GradingImportAction::Keep, None)
        } else if matches!(score_raw.as_str(), "-" | "–" | "—") {
            (GradingImportAction::Clear, None)
        } else {
            let Some(points_milli) = parse_score_milli(&score_raw) else {
                return Err(format!(
                    "Dòng {line}: điểm '{score_raw}' của {} không phải số hợp lệ. Để trống để giữ điểm cũ, nhập - để xóa điểm đã chấm.",
                    student.name
                ));
            };
            if points_milli > max_milli {
                return Err(format!(
                    "Dòng {line}: điểm {} của {} vượt điểm tối đa {} của mục {item_id}.",
                    milli_json(points_milli),
                    student.name,
                    milli_json(max_milli)
                ));
            }
            (GradingImportAction::Set, Some(points_milli))
        };
        items.push(GradingImportItem {
            student_id,
            kind,
            item_id,
            action,
            points_milli,
            comment: comment.chars().take(500).collect(),
        });
    }
    Ok(items)
}

fn apply_grading_items(session: &mut Session, items: &[GradingImportItem], source: &str) {
    for item in items {
        if item.action == GradingImportAction::Keep {
            continue;
        }
        let Some(student) = session
            .roster
            .iter_mut()
            .find(|s| s.student_id == item.student_id)
        else {
            continue;
        };
        let slot_list = if item.kind == "Tự luận" {
            &mut student.essay_scores
        } else {
            &mut student.practical_scores
        };
        let old = slot_list
            .iter()
            .find(|(id, _, _)| id == &item.item_id)
            .map(|(_, p, _)| *p);
        let new_label = match item.action {
            GradingImportAction::Set => {
                let points = item.points_milli.unwrap_or(0);
                match slot_list.iter_mut().find(|(id, _, _)| id == &item.item_id) {
                    Some(slot) => {
                        slot.1 = points;
                        slot.2 = item.comment.clone();
                    }
                    None => slot_list.push((
                        item.item_id.clone(),
                        points,
                        item.comment.clone(),
                    )),
                }
                format!("{} điểm", milli_json(points))
            }
            GradingImportAction::Clear => {
                slot_list.retain(|(id, _, _)| id != &item.item_id);
                "đã xóa điểm (chờ chấm lại)".to_string()
            }
            GradingImportAction::Keep => unreachable!("đã bỏ qua ở trên"),
        };
        student.events.push((
            now_unix(),
            "grading_import".to_string(),
            format!(
                "{} {} {}: {} -> {} ({})",
                item.kind,
                item.item_id,
                source,
                old.map(|p| format!("{} điểm", milli_json(p)))
                    .unwrap_or_else(|| "chưa chấm".into()),
                new_label,
                item.comment
            ),
        ));
    }
}

impl ExamManager {
    /// Phiếu chấm Excel của ca đang chọn: danh sách lớp đúng thứ tự,
    /// điểm tự động, bài tự luận, hướng dẫn chấm, cột điểm/nhận xét.
    pub fn grading_sheet_xlsx(&self) -> Result<Vec<u8>, String> {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return Err("Chưa chọn ca kiểm tra nào để xuất phiếu chấm.".into());
        };
        Ok(build_xlsx_generic("Phieu cham", &grading_sheet_rows(session)))
    }

    /// Gói bài làm ZIP: phiếu chấm + thư mục từng học sinh
    /// (STT_MaHS_HoTen) gồm bài tự luận .txt, tổng hợp .txt và file
    /// thực hành đã thu/kiểm chứng. File thiếu/hỏng ghi rõ trong tổng hợp.
    pub fn submissions_zip(&self) -> Result<Vec<u8>, String> {
        let (session, data_dir) = {
            let inner = self.lock();
            let Some(session) = &inner.session else {
                return Err("Chưa chọn ca kiểm tra nào để tải gói bài làm.".into());
            };
            (session.clone(), inner.data_dir.clone())
        };
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        entries.push((
            "00_HUONG_DAN.txt".to_string(),
            format!(
                "Gói bài làm QLPM-AI\nCa: {} - {}\nLớp: {}\nPhòng: {}\n\n\
                 - Phieu_Cham.xlsx: chấm điểm vào cột Điểm chấm + Nhận xét rồi tải lên app ở mục Tải phiếu chấm lên để tổng hợp.\n\
                 - Mỗi thư mục STT_MaHS_HoTen chứa bài tự luận, tổng hợp điểm và file thực hành đã thu của học sinh đó.\n\
                 - Để trống Điểm chấm = giữ nguyên điểm cũ; nhập - vào Điểm chấm = xóa điểm đã chấm (về chờ chấm), app sẽ hiện bảng xem trước và yêu cầu xác nhận riêng trước khi xóa. Không đổi Mã học sinh, Mã mục hay dòng đầu của phiếu chấm.\n",
                session.exam.title, session.id, session.class_name, session.room_name
            )
            .into_bytes(),
        ));
        entries.push((
            "Phieu_Cham.xlsx".to_string(),
            build_xlsx_generic("Phieu cham", &grading_sheet_rows(&session)),
        ));
        for (idx, student) in session.roster.iter().enumerate() {
            let folder = format!(
                "{:02}_{}_{}",
                idx + 1,
                safe_zip_segment(&student.student_id),
                safe_zip_segment(&student.name)
            );
            let g = grade_student(&session, student);
            let absent = student.is_absent_or_exempt();
            let mut summary = format!(
                "Học sinh: {} ({})\nLớp: {}\nTrạng thái: {}\nMáy: {}\n\
                 Điểm tự động: {}\nĐiểm tự luận đã chấm: {}\n",
                student.name,
                student.student_id,
                session.class_name,
                student_status_label(&session, student),
                student.machine_id,
                milli_json(g.auto_milli),
                milli_json(g.essay_milli)
            );
            if session.practical.enabled {
                summary.push_str(&format!(
                    "Thực hành: trạng thái {}, điểm tính vào tổng {}\n",
                    student.practical_status,
                    milli_json(g.practical_final_milli)
                ));
            }
            if absent {
                summary.push_str("Điểm thang 10: (vắng/miễn thi, để trống)\n");
            } else {
                summary.push_str(&format!(
                    "Điểm tổng: {} / {}\nĐiểm thang 10: {:.2}\n",
                    milli_json(g.total_milli),
                    milli_json(g.max_milli),
                    score10(g.total_milli, g.max_milli)
                ));
            }
            if !g.pending_qids.is_empty() {
                summary.push_str(&format!(
                    "Còn chờ chấm {} câu tự luận.\n",
                    g.pending_qids.len()
                ));
            }
            // Bài tự luận từng câu.
            let mut essay_text = String::new();
            for question in session
                .exam
                .questions
                .iter()
                .filter(|q| matches!(q.kind, Kind::Essay))
            {
                let answer = student
                    .answers
                    .iter()
                    .find(|a| a.qid == question.id)
                    .map(|a| a.text.as_str())
                    .unwrap_or("");
                essay_text.push_str(&format!(
                    "Câu {} (tối đa {} điểm): {}\nBài làm:\n{}\n",
                    question.id,
                    milli_json(question.points_milli),
                    question.text,
                    if answer.trim().is_empty() { "(bỏ trống)" } else { answer }
                ));
                if let Some(guide) = question.correct.first() {
                    if !guide.trim().is_empty() {
                        essay_text.push_str(&format!("Hướng dẫn chấm: {guide}\n"));
                    }
                }
                if let Some((points, comment)) = student.essay_score(&question.id) {
                    essay_text.push_str(&format!(
                        "Đã chấm: {} điểm. Nhận xét: {}\n",
                        milli_json(points),
                        comment
                    ));
                }
                essay_text.push('\n');
            }
            if !essay_text.is_empty() {
                entries.push((
                    format!("{folder}/BaiTuLuan.txt"),
                    essay_text.into_bytes(),
                ));
            }
            // File thực hành đã thu: chỉ đóng gói bản còn khớp kiểm chứng.
            for file in &student.practical_files {
                let rel = file.relative_path.replace('\\', "/");
                if rel.split('/').any(|seg| seg == ".." || seg.is_empty()) {
                    summary.push_str(&format!("File {rel}: đường dẫn không an toàn, không đóng gói.\n"));
                    continue;
                }
                let path = data_dir.join(&file.saved_relative);
                match hash_file(&path) {
                    Ok((len, digest)) if len == file.size && digest == file.sha256_hex => {
                        match std::fs::read(&path) {
                            Ok(data) => entries.push((
                                format!(
                                    "{folder}/ThucHanh/{}",
                                    rel.split('/')
                                        .map(safe_zip_segment)
                                        .collect::<Vec<_>>()
                                        .join("/")
                                ),
                                data,
                            )),
                            Err(e) => summary
                                .push_str(&format!("File {rel}: không đọc được khi đóng gói ({e}).\n")),
                        }
                    }
                    _ => summary.push_str(&format!(
                        "File {rel}: bản đã lưu không còn khớp kiểm chứng, không đóng gói.\n"
                    )),
                }
            }
            entries.push((format!("{folder}/TongHop.txt"), summary.into_bytes()));
        }
        let refs: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        Ok(zip_stored(&refs))
    }

    /// Gói phúc khảo cả lớp ZIP: phiếu HTML từng học sinh đúng thứ tự
    /// danh sách lớp, trang mục lục, bảng điểm Excel/CSV và phổ điểm.
    /// Vắng/miễn thi vẫn có phiếu trạng thái, điểm để trống.
    pub fn appeal_all_zip(&self) -> Result<Vec<u8>, String> {
        let session = {
            let inner = self.lock();
            let Some(session) = &inner.session else {
                return Err("Chưa chọn ca kiểm tra nào để tải gói phúc khảo cả lớp.".into());
            };
            session.clone()
        };
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        let mut index_rows = String::new();
        let mut graded_scores: Vec<f64> = Vec::new();
        let mut bands = [0usize; 4]; // Giỏi, Khá, Đạt, Chưa đạt
        let (mut absent, mut exempt, mut pending_students, mut not_submitted) = (0, 0, 0, 0);
        for (idx, student) in session.roster.iter().enumerate() {
            let folder = format!(
                "{:02}_{}_{}",
                idx + 1,
                safe_zip_segment(&student.student_id),
                safe_zip_segment(&student.name)
            );
            let path = format!("{folder}/PhieuPhucKhao.html");
            let g = grade_student(&session, student);
            let pending = g.pending_qids.len() + g.practical_pending;
            let status = student_status_label(&session, student);
            let score = score10(g.total_milli, g.max_milli);
            let graded = !student.is_absent_or_exempt() && student.submitted && pending == 0;
            let band = if !graded {
                ""
            } else if score >= 8.0 {
                bands[0] += 1;
                "Giỏi"
            } else if score >= 6.5 {
                bands[1] += 1;
                "Khá"
            } else if score >= 5.0 {
                bands[2] += 1;
                "Đạt"
            } else {
                bands[3] += 1;
                "Chưa đạt"
            };
            if graded {
                graded_scores.push(score);
            }
            if student.attendance_status == "absent" {
                absent += 1;
            } else if student.attendance_status == "exempt" {
                exempt += 1;
            } else if !student.submitted {
                not_submitted += 1;
            } else if pending > 0 {
                pending_students += 1;
            }
            let html = if student.is_absent_or_exempt() || student.machine_id.is_empty() {
                format!(
                    "<!doctype html><html lang=\"vi\"><head><meta charset=\"utf-8\">\
                     <title>Phiếu phúc khảo {}</title><style>body{{font-family:Arial,sans-serif;margin:32px;line-height:1.5}}\
                     @media print{{button{{display:none}}}}</style></head><body>\
                     <button onclick=\"window.print()\">In phiếu</button>\
                     <h1>Phiếu phúc khảo bài kiểm tra</h1>\
                     <p><b>{}</b> · {} · Lớp {}</p>\
                     <p>Học sinh: <b>{}</b> ({})</p>\
                     <p>Trạng thái: <b>{}</b></p>\
                     <p>{}</p></body></html>",
                    html_escape(&student.name),
                    html_escape(&session.exam.title),
                    html_escape(&session.exam.subject),
                    html_escape(&session.class_name),
                    html_escape(&student.name),
                    html_escape(&student.student_id),
                    html_escape(status),
                    if student.is_absent_or_exempt() {
                        "Học sinh vắng/miễn thi: giữ nguyên dòng trong bảng điểm, điểm để trống."
                    } else {
                        "Học sinh chưa gắn máy/chưa có bài nộp trong ca này nên chưa có phiếu bài làm chi tiết."
                    }
                )
            } else {
                Self::appeal_html_for(&session, &student.machine_id)?
            };
            entries.push((path.clone(), html.into_bytes()));
            index_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                idx + 1,
                html_escape(&student.student_id),
                html_escape(&path),
                html_escape(&student.name),
                html_escape(status),
                if student.is_absent_or_exempt() {
                    String::new()
                } else if pending > 0 {
                    format!("{score:.2} (tạm tính)")
                } else if student.submitted {
                    format!("{score:.2}")
                } else {
                    String::new()
                },
                html_escape(band)
            ));
        }
        let average = if graded_scores.is_empty() {
            None
        } else {
            Some(graded_scores.iter().sum::<f64>() / graded_scores.len() as f64)
        };
        let distribution = format!(
            "Phổ điểm ca {} - Lớp {}\n\
             Sĩ số: {}\nĐã có điểm: {}\nGiỏi (>=8,0): {}\nKhá (>=6,5): {}\nĐạt (>=5,0): {}\nChưa đạt (<5,0): {}\n\
             Điểm trung bình (chỉ bài đã có điểm): {}\nChờ chấm: {}\nChưa nộp: {}\nVắng: {}\nMiễn thi: {}\n",
            session.exam.title,
            session.class_name,
            session.roster.len(),
            graded_scores.len(),
            bands[0],
            bands[1],
            bands[2],
            bands[3],
            average.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into()),
            pending_students,
            not_submitted,
            absent,
            exempt
        );
        let index = format!(
            "<!doctype html><html lang=\"vi\"><head><meta charset=\"utf-8\">\
             <title>Gói phúc khảo cả lớp</title><style>body{{font-family:Arial,sans-serif;margin:32px;line-height:1.5}}\
             table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #cbd5e1;padding:6px 8px;text-align:left}}\
             @media print{{button{{display:none}}}}</style></head><body>\
             <button onclick=\"window.print()\">In mục lục</button>\
             <h1>Gói phúc khảo cả lớp</h1><p><b>{}</b> · {} · Lớp {} · Phòng {}</p>\
             <pre>{}</pre><table><thead><tr><th>STT</th><th>Mã học sinh</th><th>Họ tên</th>\
             <th>Trạng thái</th><th>Thang 10</th><th>Xếp loại</th></tr></thead><tbody>{}</tbody></table>\
             </body></html>",
            html_escape(&session.exam.title),
            html_escape(&session.exam.subject),
            html_escape(&session.class_name),
            html_escape(&session.room_name),
            html_escape(&distribution),
            index_rows
        );
        let mut all_entries = vec![
            ("00_MucLucPhucKhao.html".to_string(), index.into_bytes()),
            ("01_PhoDiem.txt".to_string(), distribution.into_bytes()),
            ("02_BangDiemTongHop.xlsx".to_string(), Self::export_xlsx_for(&session)),
            (
                "03_BangDiemTongHop.csv".to_string(),
                Self::export_csv_for(&session).into_bytes(),
            ),
        ];
        all_entries.extend(entries);
        let refs: Vec<(&str, &[u8])> = all_entries
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        Ok(zip_stored(&refs))
    }


    /// Tải lẻ một file thực hành đã thu của một học sinh (Tab Chấm
    /// bài): chỉ tra đúng học sinh + đúng đường dẫn tương đối đã ghi
    /// trong ca, file trên đĩa phải còn khớp dung lượng/SHA-256 và
    /// nằm thật dưới thư mục dữ liệu máy giáo viên. Không nhận đường
    /// dẫn tuyệt đối/`..` từ giao diện, không lộ đường dẫn nội bộ.
    pub fn practical_file_download(
        &self,
        machine_id: &str,
        relative_path: &str,
    ) -> Result<(String, Vec<u8>), String> {
        let (student_id, file, data_dir) = {
            let inner = self.lock();
            let Some(session) = &inner.session else {
                return Err("Chưa chọn ca kiểm tra nào để tải file thực hành.".into());
            };
            let student = session
                .roster
                .iter()
                .find(|s| s.machine_id == machine_id)
                .ok_or_else(|| "Máy học sinh này không nằm trong ca đang chọn.".to_string())?;
            let wanted = relative_path.replace('\\', "/");
            let file = student
                .practical_files
                .iter()
                .find(|f| f.relative_path.replace('\\', "/") == wanted)
                .cloned()
                .ok_or_else(|| {
                    "File thực hành này không có trong bài đã thu của học sinh.".to_string()
                })?;
            (student.student_id.clone(), file, inner.data_dir.clone())
        };
        let saved = Path::new(&file.saved_relative);
        if saved.is_absolute()
            || saved.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            return Err("Đường dẫn file đã lưu không an toàn, không tải file này.".into());
        }
        let root = data_dir
            .canonicalize()
            .map_err(|e| format!("Không mở được thư mục dữ liệu máy giáo viên: {e}"))?;
        let path = root
            .join(saved)
            .canonicalize()
            .map_err(|_| "File thực hành đã lưu không còn trên máy giáo viên.".to_string())?;
        if !path.starts_with(&root) {
            return Err("File thực hành nằm ngoài thư mục dữ liệu, không tải file này.".into());
        }
        let (len, digest) = hash_file(&path)?;
        if len != file.size || digest != file.sha256_hex {
            return Err(
                "Bản file đã lưu không còn khớp kiểm chứng dung lượng/SHA-256, không tải để tránh chấm nhầm bản."
                    .into(),
            );
        }
        let data = std::fs::read(&path)
            .map_err(|e| format!("Không đọc được file thực hành đã lưu: {e}"))?;
        if data.len() as u64 != file.size {
            return Err("File thực hành thay đổi trong lúc đọc, thầy tải lại giúp em.".into());
        }
        let base = file
            .relative_path
            .replace('\\', "/")
            .rsplit('/')
            .next()
            .unwrap_or("bai-thuc-hanh")
            .to_string();
        Ok((
            format!(
                "{}_{}",
                safe_zip_segment(&student_id),
                safe_zip_segment(&base)
            ),
            data,
        ))
    }

    /// Xem trước đối chiếu phiếu chấm tải lên, chưa áp dụng.
    pub fn preview_grading_import_json(&self, bytes: &[u8]) -> Result<String, String> {
        let inner = self.lock();
        let Some(session) = &inner.session else {
            return Err("Chưa chọn ca kiểm tra nào để đối chiếu phiếu chấm.".into());
        };
        let items = parse_grading_import(session, bytes)?;
        let mut simulated = session.clone();
        apply_grading_items(&mut simulated, &items, "xem trước");
        let mut changed = 0usize;
        let (mut set_count, mut clear_count, mut keep_count) = (0usize, 0usize, 0usize);
        let rows: Vec<String> = items
            .iter()
            .map(|item| {
                let student = session
                    .roster
                    .iter()
                    .find(|s| s.student_id == item.student_id)
                    .expect("đã kiểm tra khi phân tích phiếu");
                let old = if item.kind == "Tự luận" {
                    student.essay_score(&item.item_id).map(|(p, _)| p)
                } else {
                    student.practical_score(&item.item_id).map(|(p, _)| p)
                };
                let (action, new_milli) = match item.action {
                    GradingImportAction::Keep => {
                        keep_count += 1;
                        ("keep", old)
                    }
                    GradingImportAction::Set => {
                        set_count += 1;
                        if old != item.points_milli {
                            changed += 1;
                        }
                        ("set", item.points_milli)
                    }
                    GradingImportAction::Clear => {
                        clear_count += 1;
                        if old.is_some() {
                            changed += 1;
                        }
                        ("clear", None)
                    }
                };
                let after = simulated
                    .roster
                    .iter()
                    .find(|s| s.student_id == item.student_id)
                    .map(|s| grade_student(&simulated, s));
                format!(
                    "{{\"student_id\":{},\"name\":{},\"kind\":{},\"item_id\":{},\
                     \"action\":{},\"old_milli\":{},\"new_milli\":{},\"comment\":{},\"score10_after\":{}}}",
                    jstr(&item.student_id),
                    jstr(&student.name),
                    jstr(&item.kind),
                    jstr(&item.item_id),
                    jstr(action),
                    jopt_i64(old),
                    jopt_i64(new_milli),
                    jstr(&item.comment),
                    after
                        .map(|g| format!("{:.2}", score10(g.total_milli, g.max_milli)))
                        .unwrap_or_else(|| "null".into())
                )
            })
            .collect();
        Ok(format!(
            "{{\"ok\":true,\"count\":{},\"changed\":{},\"set_count\":{},\"clear_count\":{},\"keep_count\":{},\"rows\":[{}]}}",
            items.len(),
            changed,
            set_count,
            clear_count,
            keep_count,
            rows.join(",")
        ))
    }

    /// Áp dụng phiếu chấm đã chấm: kiểm tra lại trọn phiếu trong cùng
    /// lần sửa ca, cập nhật hàng loạt, giữ lịch sử cũ -> mới.
    pub fn apply_grading_import_json(&self, bytes: &[u8], confirm_clear: bool) -> Result<String, String> {
        let bytes = bytes.to_vec();
        let (mut set_count, mut clear_count, mut keep_count) = (0usize, 0usize, 0usize);
        self.mutate_session(|session| {
            let items = parse_grading_import(session, &bytes)?;
            clear_count = items
                .iter()
                .filter(|i| i.action == GradingImportAction::Clear)
                .count();
            if clear_count > 0 && !confirm_clear {
                return Err(format!(
                    "Phiếu có {clear_count} mục nhập - để xóa điểm đã chấm. Thầy xem bảng đối chiếu và tích xác nhận xóa điểm rồi mới tải lên tổng hợp; chưa áp dụng dòng nào."
                ));
            }
            set_count = items
                .iter()
                .filter(|i| i.action == GradingImportAction::Set)
                .count();
            keep_count = items
                .iter()
                .filter(|i| i.action == GradingImportAction::Keep)
                .count();
            apply_grading_items(session, &items, "phiếu Excel tải lên");
            Ok(())
        })?;
        let count = set_count + clear_count;
        Ok(format!(
            "{{\"ok\":true,\"count\":{count},\"set_count\":{set_count},\"clear_count\":{clear_count},\"keep_count\":{keep_count},\"message\":\"Đã tổng hợp {set_count} mục điểm mới, xóa {clear_count} mục điểm, giữ nguyên {keep_count} mục để trống từ phiếu chấm Excel; điểm thang 10 và bảng điểm đã cập nhật, lịch sử cũ/mới được giữ trong nhật ký bài làm.\"}}"
        ))
    }

    /// Chấm tự luận hàng loạt trên app (lưu tất cả một lượt): kiểm tra
    /// mọi dòng trước, sai một dòng là không lưu dòng nào.
    pub fn set_essay_scores_bulk(
        &self,
        items: &[(String, String, i64, String)],
    ) -> Result<usize, String> {
        let items = items.to_vec();
        let count = items.len();
        self.mutate_session(|session| {
            for (machine_id, qid, points_milli, _) in &items {
                let question = session
                    .exam
                    .questions
                    .iter()
                    .find(|q| &q.id == qid)
                    .ok_or_else(|| "Không tìm thấy câu hỏi này trong đề.".to_string())?;
                if !matches!(question.kind, Kind::Essay) {
                    return Err("Câu này chấm tự động, không chấm tay được.".into());
                }
                if *points_milli < 0 || *points_milli > question.points_milli {
                    return Err(format!(
                        "Điểm chấm vượt điểm tối đa của câu ({} điểm).",
                        milli_json(question.points_milli)
                    ));
                }
                if session.student_mut(machine_id).is_none() {
                    return Err(format!(
                        "Máy {machine_id} không nằm trong danh sách lớp của ca này."
                    ));
                }
            }
            for (machine_id, qid, points_milli, comment) in &items {
                let student = session
                    .student_mut(machine_id)
                    .expect("đã kiểm tra ở vòng trên");
                let old = student.essay_score(qid).map(|(p, _)| p);
                match student.essay_scores.iter_mut().find(|(q, _, _)| q == qid) {
                    Some(slot) => {
                        slot.1 = *points_milli;
                        slot.2 = comment.clone();
                    }
                    None => student
                        .essay_scores
                        .push((qid.clone(), *points_milli, comment.clone())),
                }
                student.events.push((
                    now_unix(),
                    "grading_import".to_string(),
                    format!(
                        "Tự luận {qid} chấm trên app: {} -> {} điểm ({})",
                        old.map(milli_json).unwrap_or_else(|| "chưa chấm".into()),
                        milli_json(*points_milli),
                        comment
                    ),
                ));
            }
            Ok(())
        })?;
        Ok(count)
    }
}
