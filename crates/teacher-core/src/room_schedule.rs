//! Lịch phòng máy (Mốc 3): lịch lặp hằng tuần theo học kỳ cho từng
//! phòng, thứ 2–thứ 7, sáng 5 tiết + chiều 5 tiết.
//!
//! Lưu bền vững tại `server_data/LichPhong/lich_phong.tsv` (ghi nguyên
//! tử qua tệp tạm + rename). Mỗi dòng là một chuỗi lặp (series):
//! id, room_id, room_name, weekday (2=thứ 2 .. 7=thứ 7), session
//! (morning|afternoon), period (1..=5), class_name, subject, teacher,
//! note, semester_start, semester_end, exceptions (danh sách ngày
//! YYYY-MM-DD cách nhau dấu phẩy — các buổi đã xóa riêng lẻ).
//!
//! Chặn trùng lịch: hai chuỗi cùng phòng + cùng thứ/buổi/tiết chỉ
//! trùng khi tồn tại ít nhất một ngày học thật thuộc cả hai khoảng
//! học kỳ và ngày đó chưa bị xóa riêng ở chuỗi cũ. Nhờ vậy xóa một
//! buổi trong chuỗi rồi đặt lịch khác đúng buổi đó vẫn được, còn
//! trùng các tuần còn lại vẫn bị chặn kèm thông tin lớp đang giữ chỗ.

use crate::records::validate_date;
use qlpm_common::crypto::{hex_encode, random_bytes};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SCHEDULE_DIR: &str = "LichPhong";
pub const SCHEDULE_FILE: &str = "lich_phong.tsv";
pub const MAX_SCHEDULE_ENTRIES: usize = 2_000;
/// Học kỳ dài nhất chấp nhận (khoảng 1 năm học) để chặn khoảng lặp vô hạn.
pub const MAX_SEMESTER_DAYS: i64 = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleEntry {
    pub id: String,
    /// Id hồ sơ phòng; rỗng khi chạy chế độ biến môi trường (một phòng).
    pub room_id: String,
    pub room_name: String,
    /// 2 = thứ 2 .. 7 = thứ 7.
    pub weekday: u8,
    /// "morning" | "afternoon".
    pub session: String,
    /// 1..=5 trong buổi.
    pub period: u8,
    pub class_name: String,
    pub subject: String,
    pub teacher: String,
    pub note: String,
    pub semester_start: String,
    pub semester_end: String,
    /// Ngày các buổi đã xóa riêng khỏi chuỗi (YYYY-MM-DD).
    pub exceptions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleOccurrence {
    pub entry_id: String,
    pub date: String,
    pub weekday: u8,
    pub session: String,
    pub period: u8,
    pub class_name: String,
    pub subject: String,
    pub teacher: String,
    pub note: String,
    pub room_id: String,
    pub room_name: String,
}

// --- Ngày tháng -------------------------------------------------------
// days_from_civil / civil_from_days: thuật toán Howard Hinnant, khớp
// bản sao trong records.rs nhưng ở đây cần cả hai chiều + thứ trong tuần.

pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

pub fn parse_date_days(date: &str) -> Option<i64> {
    if !validate_date(date) {
        return None;
    }
    let year: i64 = date[0..4].parse().ok()?;
    let month: u32 = date[5..7].parse().ok()?;
    let day: u32 = date[8..10].parse().ok()?;
    Some(days_from_civil(year, month, day))
}

pub fn format_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Thứ trong tuần theo quy ước Việt Nam: 2 = thứ 2 .. 7 = thứ 7,
/// 8 = chủ nhật. 1970-01-01 (ngày 0) là thứ 5.
pub fn weekday_of_days(days: i64) -> u8 {
    let iso = (days + 3).rem_euclid(7) + 1; // 1 = thứ 2 .. 7 = chủ nhật
    if iso == 7 {
        8
    } else {
        (iso + 1) as u8
    }
}

pub fn weekday_label(weekday: u8) -> String {
    match weekday {
        2..=7 => format!("Thứ {weekday}"),
        8 => "Chủ nhật".to_string(),
        _ => format!("Thứ {weekday}"),
    }
}

pub fn session_label(session: &str) -> &'static str {
    if session == "afternoon" {
        "chiều"
    } else {
        "sáng"
    }
}

/// Thứ 2 của tuần chứa `date` (tuần học T2–T7; chủ nhật thuộc tuần
/// bắt đầu thứ 2 hôm sau để giao diện luôn hiện tuần sắp tới).
pub fn monday_of_week(date: &str) -> Option<String> {
    let days = parse_date_days(date)?;
    let wd = weekday_of_days(days);
    let monday = if wd == 8 {
        days + 1
    } else {
        days - (wd as i64 - 2)
    };
    Some(format_days(monday))
}

fn clean_field(raw: &str, max_chars: usize, label: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.chars().count() > max_chars {
        return Err(format!("{label} quá dài: tối đa {max_chars} ký tự."));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(format!("{label} chứa ký tự điều khiển không hợp lệ."));
    }
    Ok(value.to_string())
}

impl ScheduleEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        room_id: &str,
        room_name: &str,
        weekday: u8,
        session: &str,
        period: u8,
        class_name: &str,
        subject: &str,
        teacher: &str,
        note: &str,
        semester_start: &str,
        semester_end: &str,
    ) -> Result<Self, String> {
        let entry = ScheduleEntry {
            id: hex_encode(&random_bytes(8)),
            room_id: clean_field(room_id, 64, "Mã hồ sơ phòng")?,
            room_name: clean_field(room_name, 80, "Tên phòng")?,
            weekday,
            session: session.trim().to_ascii_lowercase(),
            period,
            class_name: clean_field(class_name, 40, "Tên lớp")?,
            subject: clean_field(subject, 80, "Môn học")?,
            teacher: clean_field(teacher, 80, "Tên giáo viên")?,
            note: clean_field(note, 200, "Ghi chú")?,
            semester_start: semester_start.trim().to_string(),
            semester_end: semester_end.trim().to_string(),
            exceptions: Vec::new(),
        };
        entry.validate()?;
        Ok(entry)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.room_name.is_empty() {
            return Err("Thầy chọn phòng cho lịch giúp em.".to_string());
        }
        if !(2..=7).contains(&self.weekday) {
            return Err("Lịch phòng chỉ xếp từ thứ 2 đến thứ 7.".to_string());
        }
        if self.session != "morning" && self.session != "afternoon" {
            return Err("Buổi học phải là sáng hoặc chiều.".to_string());
        }
        if !(1..=5).contains(&self.period) {
            return Err("Mỗi buổi chỉ có tiết 1 đến tiết 5.".to_string());
        }
        if self.class_name.is_empty() {
            return Err("Thầy nhập lớp học cho buổi này giúp em, ví dụ: 7A9.".to_string());
        }
        let start = parse_date_days(&self.semester_start)
            .ok_or_else(|| "Ngày bắt đầu học kỳ không hợp lệ (cần dạng YYYY-MM-DD).".to_string())?;
        let end = parse_date_days(&self.semester_end).ok_or_else(|| {
            "Ngày kết thúc học kỳ không hợp lệ (cần dạng YYYY-MM-DD).".to_string()
        })?;
        if end < start {
            return Err("Ngày kết thúc học kỳ phải sau hoặc bằng ngày bắt đầu.".to_string());
        }
        if end - start > MAX_SEMESTER_DAYS {
            return Err(format!(
                "Khoảng học kỳ quá dài (tối đa {MAX_SEMESTER_DAYS} ngày). Thầy tách theo từng học kỳ giúp em."
            ));
        }
        // Khoảng học kỳ phải chứa ít nhất một buổi đúng thứ đã chọn,
        // nếu không chuỗi lặp rỗng và chỉ gây nhiễu khi chặn trùng.
        if self.occurrence_days().next().is_none() {
            return Err(format!(
                "Khoảng học kỳ đã chọn không có {} nào. Thầy kiểm tra lại ngày bắt đầu/kết thúc giúp em.",
                weekday_label(self.weekday).to_lowercase()
            ));
        }
        for ex in &self.exceptions {
            let Some(days) = parse_date_days(ex) else {
                return Err(format!("Ngày ngoại lệ '{ex}' không hợp lệ."));
            };
            if days < start || days > end || weekday_of_days(days) != self.weekday {
                return Err(format!("Ngày ngoại lệ '{ex}' không thuộc chuỗi lịch này."));
            }
        }
        Ok(())
    }

    /// Mọi ngày học thật của chuỗi (chưa trừ ngoại lệ), tăng dần.
    pub fn occurrence_days(&self) -> impl Iterator<Item = i64> + '_ {
        let start = parse_date_days(&self.semester_start).unwrap_or(0);
        let end = parse_date_days(&self.semester_end).unwrap_or(-1);
        let offset = (self.weekday as i64 - weekday_of_days(start) as i64).rem_euclid(7);
        let first = start + offset;
        (0..)
            .map(move |i| first + i * 7)
            .take_while(move |d| *d <= end)
    }

    pub fn occurs_on(&self, date: &str) -> bool {
        let Some(days) = parse_date_days(date) else {
            return false;
        };
        weekday_of_days(days) == self.weekday
            && self.occurrence_days().any(|d| d == days)
            && !self.exceptions.iter().any(|e| e == date)
    }

    fn same_room(&self, other: &ScheduleEntry) -> bool {
        if !self.room_id.is_empty() && !other.room_id.is_empty() {
            self.room_id == other.room_id
        } else {
            self.room_name.eq_ignore_ascii_case(&other.room_name)
        }
    }

    /// Ngày trùng đầu tiên với `other` (cùng phòng/thứ/buổi/tiết và
    /// còn ít nhất một buổi học thật chung chưa bị xóa riêng).
    pub fn first_conflict_date(&self, other: &ScheduleEntry) -> Option<String> {
        if self.id == other.id
            || !self.same_room(other)
            || self.weekday != other.weekday
            || self.session != other.session
            || self.period != other.period
        {
            return None;
        }
        let other_ex: BTreeSet<&str> = other.exceptions.iter().map(|s| s.as_str()).collect();
        let self_ex: BTreeSet<&str> = self.exceptions.iter().map(|s| s.as_str()).collect();
        for days in self.occurrence_days() {
            let date = format_days(days);
            if self_ex.contains(date.as_str()) || other_ex.contains(date.as_str()) {
                continue;
            }
            if other.occurs_on(&date) {
                return Some(date);
            }
        }
        None
    }

    pub fn slot_label(&self) -> String {
        format!(
            "{} tiết {} {}",
            weekday_label(self.weekday),
            self.period,
            session_label(&self.session)
        )
    }
}

fn escape_field(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct RoomScheduleStore {
    path: PathBuf,
}

impl RoomScheduleStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(SCHEDULE_DIR).join(SCHEDULE_FILE),
        }
    }

    pub fn load(&self) -> Result<Vec<ScheduleEntry>, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(format!(
                    "Không đọc được tệp lịch phòng '{}': {e}",
                    self.path.display()
                ))
            }
        };
        let mut entries = Vec::new();
        for (idx, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<String> = line.split('\t').map(unescape_field).collect();
            if fields.len() != 13 {
                return Err(format!(
                    "Tệp lịch phòng bị hỏng ở dòng {}. Thầy giữ nguyên tệp và báo em kiểm tra, đừng xóa vội.",
                    idx + 1
                ));
            }
            let parse_u8 = |s: &str| s.parse::<u8>().unwrap_or(0);
            let entry = ScheduleEntry {
                id: fields[0].clone(),
                room_id: fields[1].clone(),
                room_name: fields[2].clone(),
                weekday: parse_u8(&fields[3]),
                session: fields[4].clone(),
                period: parse_u8(&fields[5]),
                class_name: fields[6].clone(),
                subject: fields[7].clone(),
                teacher: fields[8].clone(),
                note: fields[9].clone(),
                semester_start: fields[10].clone(),
                semester_end: fields[11].clone(),
                exceptions: if fields[12].is_empty() {
                    Vec::new()
                } else {
                    fields[12].split(',').map(|s| s.to_string()).collect()
                },
            };
            entry
                .validate()
                .map_err(|e| format!("Tệp lịch phòng bị hỏng ở dòng {}: {e}", idx + 1))?;
            entries.push(entry);
        }
        Ok(entries)
    }

    fn save(&self, entries: &[ScheduleEntry]) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("Không tạo được thư mục lịch phòng: {e}"))?;
        }
        let mut text = String::from(
            "# QLPM-AI lịch phòng: id, room_id, room_name, weekday(2-7), session, period(1-5), class, subject, teacher, note, semester_start, semester_end, exceptions\n",
        );
        for e in entries {
            let row = [
                e.id.clone(),
                e.room_id.clone(),
                e.room_name.clone(),
                e.weekday.to_string(),
                e.session.clone(),
                e.period.to_string(),
                e.class_name.clone(),
                e.subject.clone(),
                e.teacher.clone(),
                e.note.clone(),
                e.semester_start.clone(),
                e.semester_end.clone(),
                e.exceptions.join(","),
            ];
            text.push_str(
                &row.iter()
                    .map(|f| escape_field(f))
                    .collect::<Vec<_>>()
                    .join("\t"),
            );
            text.push('\n');
        }
        // Ghi nguyên tử: tệp tạm cùng thư mục rồi rename đè, mất điện
        // giữa chừng không làm hỏng lịch đã lưu.
        let tmp = self
            .path
            .with_extension(format!("tsv.tmp.{}", hex_encode(&random_bytes(4))));
        let write_result = (|| -> Result<(), String> {
            let mut file =
                fs::File::create(&tmp).map_err(|e| format!("Không ghi được lịch phòng: {e}"))?;
            file.write_all(text.as_bytes())
                .map_err(|e| format!("Không ghi được lịch phòng: {e}"))?;
            file.sync_all()
                .map_err(|e| format!("Không ghi được lịch phòng: {e}"))?;
            drop(file);
            fs::rename(&tmp, &self.path).map_err(|e| format!("Không lưu được lịch phòng: {e}"))
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        write_result
    }

    /// Danh sách chuỗi lặp, lọc theo phòng khi `room_id`/`room_name`
    /// được truyền (room_id ưu tiên; tên phòng dùng khi không có id).
    pub fn list(
        &self,
        room_id: Option<&str>,
        room_name: Option<&str>,
    ) -> Result<Vec<ScheduleEntry>, String> {
        let mut entries = self.load()?;
        if let Some(id) = room_id.filter(|s| !s.trim().is_empty()) {
            entries.retain(|e| e.room_id == id);
        } else if let Some(name) = room_name.filter(|s| !s.trim().is_empty()) {
            entries.retain(|e| e.room_name.eq_ignore_ascii_case(name.trim()));
        }
        entries.sort_by(|a, b| {
            (a.weekday, &a.session, a.period, &a.semester_start).cmp(&(
                b.weekday,
                &b.session,
                b.period,
                &b.semester_start,
            ))
        });
        Ok(entries)
    }

    /// Các buổi học thật trong tuần bắt đầu `week_start` (thứ 2),
    /// đã trừ buổi xóa riêng, lọc theo phòng như `list`.
    pub fn occurrences_in_week(
        &self,
        room_id: Option<&str>,
        room_name: Option<&str>,
        week_start: &str,
    ) -> Result<Vec<ScheduleOccurrence>, String> {
        let monday = parse_date_days(week_start)
            .ok_or_else(|| "Ngày đầu tuần không hợp lệ (cần YYYY-MM-DD).".to_string())?;
        if weekday_of_days(monday) != 2 {
            return Err("Ngày đầu tuần lịch phòng phải là thứ 2.".to_string());
        }
        let mut out = Vec::new();
        for entry in self.list(room_id, room_name)? {
            for offset in 0..6 {
                let date = format_days(monday + offset);
                if entry.occurs_on(&date) {
                    out.push(ScheduleOccurrence {
                        entry_id: entry.id.clone(),
                        date,
                        weekday: entry.weekday,
                        session: entry.session.clone(),
                        period: entry.period,
                        class_name: entry.class_name.clone(),
                        subject: entry.subject.clone(),
                        teacher: entry.teacher.clone(),
                        note: entry.note.clone(),
                        room_id: entry.room_id.clone(),
                        room_name: entry.room_name.clone(),
                    });
                }
            }
        }
        out.sort_by(|a, b| {
            (a.weekday, &a.session, a.period).cmp(&(b.weekday, &b.session, b.period))
        });
        Ok(out)
    }

    pub fn create(&self, entry: ScheduleEntry) -> Result<ScheduleEntry, String> {
        entry.validate()?;
        let mut entries = self.load()?;
        if entries.len() >= MAX_SCHEDULE_ENTRIES {
            return Err(format!(
                "Lịch phòng đã đạt tối đa {MAX_SCHEDULE_ENTRIES} chuỗi lặp. Thầy xóa lịch học kỳ cũ giúp em."
            ));
        }
        for existing in &entries {
            if let Some(date) = entry.first_conflict_date(existing) {
                return Err(format!(
                    "Trùng lịch: {} của phòng '{}' đã có lớp {} ({}) giữ chỗ, buổi trùng đầu tiên ngày {}. Thầy chọn tiết khác hoặc xóa lịch cũ giúp em.",
                    entry.slot_label(),
                    existing.room_name,
                    existing.class_name,
                    if existing.subject.is_empty() {
                        "chưa ghi môn"
                    } else {
                        &existing.subject
                    },
                    date
                ));
            }
        }
        entries.push(entry.clone());
        self.save(&entries)?;
        Ok(entry)
    }

    /// Xóa một buổi trong chuỗi lặp (thêm ngày ngoại lệ), các tuần
    /// còn lại giữ nguyên.
    pub fn delete_occurrence(&self, id: &str, date: &str) -> Result<ScheduleEntry, String> {
        if !validate_date(date) {
            return Err("Ngày buổi cần xóa không hợp lệ (cần YYYY-MM-DD).".to_string());
        }
        let mut entries = self.load()?;
        let Some(entry) = entries.iter_mut().find(|e| e.id == id) else {
            return Err("Không tìm thấy chuỗi lịch này (có thể đã bị xóa).".to_string());
        };
        if !entry.occurs_on(date) {
            return Err(format!(
                "Ngày {date} không có buổi {} của lớp {} trong chuỗi này (đã xóa trước đó hoặc ngoài học kỳ).",
                entry.slot_label().to_lowercase(),
                entry.class_name
            ));
        }
        entry.exceptions.push(date.to_string());
        entry.exceptions.sort();
        entry.exceptions.dedup();
        let updated = entry.clone();
        self.save(&entries)?;
        Ok(updated)
    }

    /// Xóa toàn bộ chuỗi lặp.
    pub fn delete_series(&self, id: &str) -> Result<ScheduleEntry, String> {
        let mut entries = self.load()?;
        let Some(pos) = entries.iter().position(|e| e.id == id) else {
            return Err("Không tìm thấy chuỗi lịch này (có thể đã bị xóa).".to_string());
        };
        let removed = entries.remove(pos);
        self.save(&entries)?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> RoomScheduleStore {
        let dir = std::env::temp_dir().join(format!(
            "qlpm-schedule-{tag}-{}",
            hex_encode(&random_bytes(4))
        ));
        RoomScheduleStore::new(&dir)
    }

    fn entry(weekday: u8, session: &str, period: u8, class: &str) -> ScheduleEntry {
        // 2026-09-07 là thứ 2; học kỳ 07/09/2026–19/12/2026.
        ScheduleEntry::new(
            "room1",
            "Phòng Tin học 1",
            weekday,
            session,
            period,
            class,
            "Tin học",
            "Trần Hữu Châu",
            "",
            "2026-09-07",
            "2026-12-19",
        )
        .unwrap()
    }

    #[test]
    fn weekday_and_monday_math() {
        assert_eq!(weekday_of_days(parse_date_days("2026-09-07").unwrap()), 2);
        assert_eq!(weekday_of_days(parse_date_days("2026-09-12").unwrap()), 7);
        assert_eq!(weekday_of_days(parse_date_days("2026-09-13").unwrap()), 8);
        assert_eq!(monday_of_week("2026-09-09").unwrap(), "2026-09-07");
        assert_eq!(monday_of_week("2026-09-13").unwrap(), "2026-09-14");
        assert_eq!(
            format_days(parse_date_days("2027-02-28").unwrap() + 1),
            "2027-03-01"
        );
    }

    #[test]
    fn create_list_filter_and_conflict() {
        let store = temp_store("conflict");
        store.create(entry(2, "morning", 1, "7A9")).unwrap();
        store.create(entry(2, "morning", 2, "7A10")).unwrap();
        store.create(entry(7, "afternoon", 5, "8A9")).unwrap();
        // Trùng phòng/thứ/buổi/tiết trong cùng học kỳ -> chặn.
        let err = store.create(entry(2, "morning", 1, "9A1")).unwrap_err();
        assert!(err.contains("Trùng lịch"), "{err}");
        assert!(err.contains("7A9"), "{err}");
        // Phòng khác cùng tiết -> được.
        let mut other = entry(2, "morning", 1, "9A1");
        other.room_id = "room2".into();
        other.room_name = "Phòng Tin học 2".into();
        store.create(other).unwrap();
        assert_eq!(store.list(Some("room1"), None).unwrap().len(), 3);
        assert_eq!(store.list(Some("room2"), None).unwrap().len(), 1);
        assert_eq!(store.list(None, Some("phòng tin học 1")).unwrap().len(), 3);
        assert_eq!(store.list(None, None).unwrap().len(), 4);
    }

    #[test]
    fn delete_one_occurrence_keeps_series_and_frees_slot() {
        let store = temp_store("exception");
        let created = store.create(entry(3, "morning", 3, "7A9")).unwrap();
        // Xóa buổi thứ 4 tuần đầu (2026-09-08 là thứ 3).
        let updated = store.delete_occurrence(&created.id, "2026-09-08").unwrap();
        assert_eq!(updated.exceptions, vec!["2026-09-08"]);
        let occ = store
            .occurrences_in_week(Some("room1"), None, "2026-09-07")
            .unwrap();
        assert!(occ.is_empty(), "buổi đã xóa không hiện trong tuần đó");
        let occ_next = store
            .occurrences_in_week(Some("room1"), None, "2026-09-14")
            .unwrap();
        assert_eq!(occ_next.len(), 1);
        assert_eq!(occ_next[0].date, "2026-09-15");
        // Xóa lại cùng buổi -> báo lỗi rõ.
        assert!(store.delete_occurrence(&created.id, "2026-09-08").is_err());
        // Ngày không thuộc chuỗi -> báo lỗi.
        assert!(store.delete_occurrence(&created.id, "2026-09-09").is_err());
        // Chuỗi một buổi đúng ngày đã xóa thì không trùng.
        let mut single = entry(3, "morning", 3, "9A9");
        single.semester_start = "2026-09-08".into();
        single.semester_end = "2026-09-08".into();
        store.create(single).unwrap();
        // Nhưng chuỗi dài vẫn trùng các tuần còn lại.
        assert!(store.create(entry(3, "morning", 3, "9A10")).is_err());
    }

    #[test]
    fn validation_and_delete_series() {
        let store = temp_store("validate");
        assert!(ScheduleEntry::new(
            "r",
            "Phòng",
            8,
            "morning",
            1,
            "7A9",
            "",
            "",
            "",
            "2026-09-07",
            "2026-12-19"
        )
        .is_err());
        assert!(ScheduleEntry::new(
            "r",
            "Phòng",
            2,
            "morning",
            6,
            "7A9",
            "",
            "",
            "",
            "2026-09-07",
            "2026-12-19"
        )
        .is_err());
        assert!(ScheduleEntry::new(
            "r",
            "Phòng",
            2,
            "evening",
            1,
            "7A9",
            "",
            "",
            "",
            "2026-09-07",
            "2026-12-19"
        )
        .is_err());
        assert!(ScheduleEntry::new(
            "r",
            "Phòng",
            2,
            "morning",
            1,
            "",
            "",
            "",
            "",
            "2026-09-07",
            "2026-12-19"
        )
        .is_err());
        assert!(ScheduleEntry::new(
            "r",
            "Phòng",
            2,
            "morning",
            1,
            "7A9",
            "",
            "",
            "",
            "2026-12-19",
            "2026-09-07"
        )
        .is_err());
        let created = store.create(entry(4, "afternoon", 1, "6A1")).unwrap();
        let removed = store.delete_series(&created.id).unwrap();
        assert_eq!(removed.class_name, "6A1");
        assert!(store.list(None, None).unwrap().is_empty());
        assert!(store.delete_series(&created.id).is_err());
    }

    #[test]
    fn persistence_round_trip_with_escapes() {
        let store = temp_store("persist");
        let mut e = entry(5, "morning", 4, "7A9");
        e.note = "Thi\tthực hành\\giữa kỳ".into();
        let created = store.create(e).unwrap();
        store.delete_occurrence(&created.id, "2026-09-10").unwrap();
        let loaded = store.list(None, None).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].note, "Thi\tthực hành\\giữa kỳ");
        assert_eq!(loaded[0].exceptions, vec!["2026-09-10"]);
    }
}
