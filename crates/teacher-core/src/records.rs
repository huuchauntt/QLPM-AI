//! Persistent attendance list + per-lesson activity log for the teacher.
//!
//! Storage lives under the teacher data dir (`server_data/` next to the
//! executable in tray/double-click mode), one TSV file per room per day:
//! - `DiemDanh/<phòng>/<YYYY-MM-DD>.tsv` — one row per machine per
//!   period (tiết suy từ giờ điểm danh): a repeated check-in from the
//!   same machine+room+date+period updates that row in place (stable
//!   `id`), while a later period the same day gets its own row instead
//!   of overwriting the earlier lesson. Rows written by older builds
//!   (one row per machine per day) keep their stored `id` and are
//!   matched by their saved period, so they stay readable/editable.
//! - `NhatKyHoatDong/<phòng>/<YYYY-MM-DD>.tsv` — append-only activity rows
//!   (connect/disconnect, check-in, hand raise/lower, send/collect,
//!   rule violations, teacher commands, chat open/close, lock/unlock,
//!   power). Routine screenshot/stream/remote-input noise never lands
//!   here: successful routine acks are filtered by
//!   [`ack_activity`], mirroring the classroom-log filter in
//!   `lan_server`, while failures still get recorded.
//! - `NhatKyLop/<phòng>/<YYYY-MM-DD>.tsv` — classroom-log lines the
//!   teacher UI posts (`POST /api/class-log`), so the log panel survives
//!   a page reload / app-window reopen. `GET /api/class-log` merges
//!   these with today's server activity rows above (mapped to
//!   `{time, type, text}`), so server-generated events appear exactly
//!   once and are never duplicated into this file.
//!
//! TSV fields escape `\\`, tab, CR and LF, so a student name or message
//! can never break the row structure. The room code / room secret is
//! never written to these files or to the CSV exports.
//!
//! `period` is inferred from the local check-in time using a common
//! Vietnamese THCS timetable (morning periods start 07:00, 07:50, 08:55,
//! 09:45, 10:35; afternoon 13:00, 13:50, 14:55, 15:45, 16:35; each
//! 45 minutes; checking in up to 15 minutes early still counts as that
//! period). Schools with a different timetable may see an approximate
//! period label — `checked_at` always keeps the exact local time, and
//! outside those windows `period` is left empty rather than guessed.

use qlpm_common::crypto::{hex_encode, sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ATTENDANCE_DIR: &str = "DiemDanh";
pub const ACTIVITY_DIR: &str = "NhatKyHoatDong";
pub const CLASS_LOG_DIR: &str = "NhatKyLop";
/// Số dòng nhật ký lớp tối đa trả về cho giao diện (dòng cuối cùng).
pub const MAX_CLASS_LOG_ENTRIES: usize = 500;
const MAX_CLASS_LOG_TEXT_CHARS: usize = 1000;
const MAX_CLASS_LOG_TYPE_CHARS: usize = 32;

const MAX_FIELD_CHARS: usize = 512;
const MAX_DETAIL_CHARS: usize = 1024;

/// One attendance row. Field names match the `/api/attendance` contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttendanceEntry {
    pub id: String,
    pub room: String,
    pub class_name: String,
    pub date: String,
    pub period: String,
    pub machine_id: String,
    pub machine_number: String,
    pub user_name: String,
    pub student_name: String,
    /// Local time `YYYY-MM-DDTHH:MM:SS` of the first check-in that day.
    pub checked_at: String,
    /// Local time of the latest update (re-check-in or teacher edit).
    pub updated_at: String,
}

/// One activity-log row. Field names match the `/api/activity-log` contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEntry {
    /// Local time `YYYY-MM-DDTHH:MM:SS`.
    pub at: String,
    pub room: String,
    pub machine_id: String,
    pub machine_number: String,
    pub student_name: String,
    /// Machine-readable kind, e.g. `connected`, `checkin`, `hand-raise`,
    /// `hand-lower`, `violation`, `lock`, `power-shutdown`, `chat-open`.
    pub kind: String,
    pub detail: String,
}

/// One classroom-log line. Field names match the `/api/class-log`
/// contract: `time` is local `HH:MM:SS`, `type` is the UI log level
/// (`info`/`success`/`warn`/`error` or a UI-defined label), `text` is
/// the rendered line. The room code/secret is never part of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassLogEntry {
    pub time: String,
    pub kind: String,
    pub text: String,
}

/// Local date/time broken out for file naming, period inference and ISO
/// display. On Windows this is the real local time (`GetLocalTime`);
/// other platforms (dev/tests) fall back to UTC, matching the existing
/// `BaiDaThu` folder dating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDateTime {
    pub date: String,
    pub time: String,
    pub iso: String,
    pub hour: u32,
    pub minute: u32,
}

impl LocalDateTime {
    pub fn new(date: &str, time: &str) -> Result<Self, String> {
        if !validate_date(date) {
            return Err(format!("Ngày không hợp lệ: '{date}' (cần YYYY-MM-DD)"));
        }
        let parts: Vec<&str> = time.split(':').collect();
        if parts.len() != 3 {
            return Err(format!("Giờ không hợp lệ: '{time}' (cần HH:MM:SS)"));
        }
        let hour: u32 = parts[0]
            .parse()
            .map_err(|_| format!("Giờ không hợp lệ: '{time}'"))?;
        let minute: u32 = parts[1]
            .parse()
            .map_err(|_| format!("Giờ không hợp lệ: '{time}'"))?;
        let second: u32 = parts[2]
            .parse()
            .map_err(|_| format!("Giờ không hợp lệ: '{time}'"))?;
        if hour > 23 || minute > 59 || second > 59 {
            return Err(format!("Giờ không hợp lệ: '{time}'"));
        }
        let time = format!("{hour:02}:{minute:02}:{second:02}");
        Ok(Self {
            iso: format!("{date}T{time}"),
            date: date.to_string(),
            time,
            hour,
            minute,
        })
    }

    pub fn now_local() -> Self {
        #[cfg(windows)]
        {
            #[repr(C)]
            struct SystemTimeWin {
                year: u16,
                month: u16,
                day_of_week: u16,
                day: u16,
                hour: u16,
                minute: u16,
                second: u16,
                milliseconds: u16,
            }
            extern "system" {
                fn GetLocalTime(system_time: *mut SystemTimeWin);
            }
            let mut st = SystemTimeWin {
                year: 0,
                month: 0,
                day_of_week: 0,
                day: 0,
                hour: 0,
                minute: 0,
                second: 0,
                milliseconds: 0,
            };
            // SAFETY: GetLocalTime only fills the struct we hand it.
            unsafe { GetLocalTime(&mut st) };
            if st.year > 0 {
                let date = format!("{:04}-{:02}-{:02}", st.year, st.month, st.day);
                let time = format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second);
                if let Ok(now) = Self::new(&date, &time) {
                    return now;
                }
            }
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (year, m, d, hour, minute, second) = civil_from_unix(secs);
        let date = format!("{year:04}-{m:02}-{d:02}");
        let time = format!("{hour:02}:{minute:02}:{second:02}");
        Self::new(&date, &time).unwrap_or(Self {
            iso: format!("{date}T{time}"),
            date,
            time,
            hour: hour as u32,
            minute: minute as u32,
        })
    }
}

/// (year, month, day, hour, minute, second) in UTC for a Unix timestamp.
fn civil_from_unix(secs: u64) -> (i64, u64, u64, u64, u64, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d, hour, minute, second)
}

/// Strict `YYYY-MM-DD` with a real calendar day (leap years included),
/// so a crafted `date` parameter can never become a path traversal.
pub fn validate_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let num = |from: usize, len: usize| -> Option<u32> { date[from..from + len].parse().ok() };
    let (Some(year), Some(month), Some(day)) = (num(0, 4), num(5, 2), num(8, 2)) else {
        return false;
    };
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= days_in_month
}

/// Infer the school period label from a local time; see module docs for
/// the timetable. Returns "" outside lesson windows.
pub fn period_for_time(hour: u32, minute: u32) -> String {
    // (start minute of day, label); each period lasts 45 minutes and a
    // check-in up to 15 minutes before the start counts as that period.
    const PERIODS: &[(u32, &str)] = &[
        (7 * 60, "Tiết 1 (sáng)"),
        (7 * 60 + 50, "Tiết 2 (sáng)"),
        (8 * 60 + 55, "Tiết 3 (sáng)"),
        (9 * 60 + 45, "Tiết 4 (sáng)"),
        (10 * 60 + 35, "Tiết 5 (sáng)"),
        (13 * 60, "Tiết 1 (chiều)"),
        (13 * 60 + 50, "Tiết 2 (chiều)"),
        (14 * 60 + 55, "Tiết 3 (chiều)"),
        (15 * 60 + 45, "Tiết 4 (chiều)"),
        (16 * 60 + 35, "Tiết 5 (chiều)"),
    ];
    let now = hour * 60 + minute;
    for (start, label) in PERIODS {
        if now + 15 >= *start && now < start + 45 {
            return label.to_string();
        }
    }
    String::new()
}

/// Stable attendance id for one machine+room+date+period (URL-safe hex).
/// The period is part of the key so two lessons on the same day at the
/// same machine are two distinct rows. Rows saved by older builds keep
/// the id already stored in their TSV line (read back verbatim), so
/// teacher edits by id keep working for them.
pub fn attendance_id(room: &str, date: &str, period: &str, machine_id: &str) -> String {
    let digest = sha256(format!("{room}\0{date}\0{period}\0{machine_id}").as_bytes());
    hex_encode(&digest[..8])
}

/// True for Windows reserved device names (`CON`, `NUL`, `COM1`...),
/// with or without an extension (`con.txt` is still the console).
pub(crate) fn is_windows_reserved_name(component: &str) -> bool {
    let stem = component
        .trim()
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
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
    )
}

fn escape_tsv_field(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape_tsv_field(raw: &str) -> String {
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

/// Room name -> one safe directory component. Distinct rooms that sanitize
/// to the same component share a folder but keep separate rows (the room
/// name itself is stored inside each row).
fn room_dir_component(room: &str) -> String {
    let mut out = String::new();
    for ch in room.trim().chars().take(80) {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    while out.contains("..") {
        out = out.replace("..", "_");
    }
    let cleaned = out
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    if !cleaned.chars().any(char::is_alphanumeric) {
        "PhongTinHoc".to_string()
    } else if is_windows_reserved_name(&cleaned) {
        // A room literally named CON/NUL/COM1... must still get a real
        // folder on Windows instead of addressing a device.
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

fn clean_field(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// File-backed attendance + activity store rooted at the teacher data dir.
/// Stateless apart from the root path: a fresh store over the same dir
/// (e.g. after a server restart) reads everything back. Callers that share
/// one store across threads must serialize writes (lan_server does).
#[derive(Debug, Clone)]
pub struct RecordsStore {
    data_dir: PathBuf,
}

impl RecordsStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    fn attendance_path(&self, room: &str, date: &str) -> PathBuf {
        self.data_dir
            .join(ATTENDANCE_DIR)
            .join(room_dir_component(room))
            .join(format!("{date}.tsv"))
    }

    fn activity_path(&self, room: &str, date: &str) -> PathBuf {
        self.data_dir
            .join(ACTIVITY_DIR)
            .join(room_dir_component(room))
            .join(format!("{date}.tsv"))
    }

    fn class_log_path(&self, room: &str, date: &str) -> PathBuf {
        self.data_dir
            .join(CLASS_LOG_DIR)
            .join(room_dir_component(room))
            .join(format!("{date}.tsv"))
    }

    /// Record (or update) one student's check-in. Same
    /// machine+room+date+period (period inferred from `now`) updates the
    /// existing row: id and first `checked_at` are kept; name/class/
    /// machine number/user name refresh and `updated_at` moves to now.
    /// A check-in in a different period the same day creates a new row,
    /// so the earlier lesson's attendance is never overwritten. Outside
    /// lesson windows the period is "" and same-day check-ins outside
    /// windows share that one row, as before.
    #[allow(clippy::too_many_arguments)]
    pub fn record_checkin(
        &self,
        room: &str,
        machine_id: &str,
        machine_number: &str,
        user_name: &str,
        student_name: &str,
        class_name: &str,
        now: &LocalDateTime,
    ) -> Result<AttendanceEntry, String> {
        let room = clean_field(room, MAX_FIELD_CHARS);
        let machine_id = clean_field(machine_id, 64);
        let student_name = clean_field(student_name, 128);
        if room.is_empty() || machine_id.is_empty() {
            return Err("Thiếu phòng hoặc mã máy khi ghi điểm danh.".to_string());
        }
        if student_name.is_empty() {
            return Err("Tên học sinh điểm danh không được để trống.".to_string());
        }
        let period = period_for_time(now.hour, now.minute);
        let path = self.attendance_path(&room, &now.date);
        let mut entries = read_attendance_file(&path);
        let entry = match entries.iter_mut().find(|e| {
            e.room == room && e.date == now.date && e.machine_id == machine_id && e.period == period
        }) {
            Some(existing) => {
                // A re-check-in that leaves class/number/user blank keeps
                // the values already saved instead of wiping them; the
                // teacher edit endpoint can still clear the class.
                let class_name = clean_field(class_name, 128);
                if !class_name.is_empty() {
                    existing.class_name = class_name;
                }
                existing.student_name = student_name;
                let machine_number = clean_field(machine_number, 20);
                if !machine_number.is_empty() {
                    existing.machine_number = machine_number;
                }
                let user_name = clean_field(user_name, 128);
                if !user_name.is_empty() {
                    existing.user_name = user_name;
                }
                existing.updated_at = now.iso.clone();
                existing.clone()
            }
            None => {
                let entry = AttendanceEntry {
                    id: attendance_id(&room, &now.date, &period, &machine_id),
                    room: room.clone(),
                    class_name: clean_field(class_name, 128),
                    date: now.date.clone(),
                    period,
                    machine_id,
                    machine_number: clean_field(machine_number, 20),
                    user_name: clean_field(user_name, 128),
                    student_name,
                    checked_at: now.iso.clone(),
                    updated_at: now.iso.clone(),
                };
                entries.push(entry.clone());
                entry
            }
        };
        write_attendance_file(&path, &entries)?;
        Ok(entry)
    }

    /// All attendance rows for one date across every room, sorted by
    /// room, class, period, machine number, machine id.
    pub fn list_attendance(&self, date: &str) -> Result<Vec<AttendanceEntry>, String> {
        self.list_attendance_for_room(date, None)
    }

    /// Attendance rows for one date, optionally restricted to one room
    /// (`None` = every room). The room value is only compared with the
    /// stored `room` field, never used as a path component, so a crafted
    /// room parameter cannot traverse the data directory. Row ids are
    /// unchanged, so editing by id works the same in either view.
    pub fn list_attendance_for_room(
        &self,
        date: &str,
        room: Option<&str>,
    ) -> Result<Vec<AttendanceEntry>, String> {
        if !validate_date(date) {
            return Err(format!("Ngày không hợp lệ: '{date}' (cần YYYY-MM-DD)"));
        }
        let mut entries = Vec::new();
        for path in day_files(&self.data_dir.join(ATTENDANCE_DIR), date) {
            entries.extend(read_attendance_file(&path));
        }
        entries.retain(|e| e.date == date);
        if let Some(room) = room {
            // Exact match (stored room names are trimmed on write); an
            // empty filter matches nothing rather than widening to all.
            let room = room.trim();
            entries.retain(|e| e.room == room);
        }
        entries.sort_by(|a, b| {
            (
                &a.room,
                &a.class_name,
                &a.period,
                &a.machine_number,
                &a.machine_id,
            )
                .cmp(&(
                    &b.room,
                    &b.class_name,
                    &b.period,
                    &b.machine_number,
                    &b.machine_id,
                ))
        });
        Ok(entries)
    }

    /// Teacher correction of a mistyped name and/or class, located by the
    /// stable row id (searched across all rooms/dates). `None` keeps the
    /// current value; an empty class clears it, an empty name is rejected.
    pub fn update_attendance(
        &self,
        id: &str,
        student_name: Option<&str>,
        class_name: Option<&str>,
        now: &LocalDateTime,
    ) -> Result<AttendanceEntry, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("Thiếu id bản ghi điểm danh cần sửa.".to_string());
        }
        if student_name.is_none() && class_name.is_none() {
            return Err("Chưa có nội dung sửa: cần student_name và/hoặc class_name.".to_string());
        }
        let new_name = match student_name {
            Some(raw) => {
                let cleaned = clean_field(raw, 128);
                if cleaned.is_empty() {
                    return Err("Tên học sinh không được để trống.".to_string());
                }
                Some(cleaned)
            }
            None => None,
        };
        let new_class = class_name.map(|raw| clean_field(raw, 128));

        let root = self.data_dir.join(ATTENDANCE_DIR);
        for path in all_tsv_files(&root) {
            let mut entries = read_attendance_file(&path);
            if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                if let Some(name) = new_name {
                    entry.student_name = name;
                }
                if let Some(class) = new_class {
                    entry.class_name = class;
                }
                entry.updated_at = now.iso.clone();
                let updated = entry.clone();
                write_attendance_file(&path, &entries)?;
                return Ok(updated);
            }
        }
        Err(format!("Không tìm thấy bản ghi điểm danh có id '{id}'."))
    }

    /// Append one activity row to today's file for its room.
    pub fn append_activity(&self, entry: &ActivityEntry) -> Result<(), String> {
        let date = entry.at.get(..10).unwrap_or_default();
        if !validate_date(date) {
            return Err(format!("Thời gian nhật ký không hợp lệ: '{}'", entry.at));
        }
        let room = clean_field(&entry.room, MAX_FIELD_CHARS);
        if room.is_empty() {
            return Err("Thiếu phòng khi ghi nhật ký hoạt động.".to_string());
        }
        let path = self.activity_path(&room, date);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("Không tạo được thư mục nhật ký '{}': {e}", parent.display())
            })?;
        }
        let line = [
            entry.at.as_str(),
            room.as_str(),
            &clean_field(&entry.machine_id, 64),
            &clean_field(&entry.machine_number, 20),
            &clean_field(&entry.student_name, MAX_FIELD_CHARS),
            &clean_field(&entry.kind, 64),
            &clean_field(&entry.detail, MAX_DETAIL_CHARS),
        ]
        .iter()
        .map(|f| escape_tsv_field(f))
        .collect::<Vec<_>>()
        .join("\t");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("Không mở được tệp nhật ký '{}': {e}", path.display()))?;
        writeln!(file, "{line}").map_err(|e| format!("Không ghi được nhật ký hoạt động: {e}"))?;
        Ok(())
    }

    /// All activity rows for one date across every room, in time order.
    pub fn list_activity(&self, date: &str) -> Result<Vec<ActivityEntry>, String> {
        self.list_activity_for_room(date, None)
    }

    /// Activity rows for one date, optionally restricted to one room
    /// (`None` = every room); see `list_attendance_for_room`.
    pub fn list_activity_for_room(
        &self,
        date: &str,
        room: Option<&str>,
    ) -> Result<Vec<ActivityEntry>, String> {
        if !validate_date(date) {
            return Err(format!("Ngày không hợp lệ: '{date}' (cần YYYY-MM-DD)"));
        }
        let mut entries = Vec::new();
        for path in day_files(&self.data_dir.join(ACTIVITY_DIR), date) {
            entries.extend(read_activity_file(&path));
        }
        entries.retain(|e| e.at.starts_with(date));
        if let Some(room) = room {
            // Exact match (stored room names are trimmed on write); an
            // empty filter matches nothing rather than widening to all.
            let room = room.trim();
            entries.retain(|e| e.room == room);
        }
        entries
            .sort_by(|a, b| (&a.at, &a.room, &a.machine_id).cmp(&(&b.at, &b.room, &b.machine_id)));
        Ok(entries)
    }

    /// Append one UI-posted classroom-log line to today's file for the
    /// room. Routine screenshot/stream noise is filtered exactly like
    /// the activity log (`Ok(None)`, nothing written); failures and
    /// meaningful lines are stored. Returns the stored entry with its
    /// server-side local timestamp.
    pub fn append_class_log(
        &self,
        room: &str,
        kind: &str,
        text: &str,
        now: &LocalDateTime,
    ) -> Result<Option<ClassLogEntry>, String> {
        let room = clean_field(room, MAX_FIELD_CHARS);
        if room.is_empty() {
            return Err("Thiếu phòng khi ghi nhật ký lớp.".to_string());
        }
        let text = clean_field(text, MAX_CLASS_LOG_TEXT_CHARS);
        if text.is_empty() {
            return Err("Nội dung nhật ký lớp không được để trống.".to_string());
        }
        if ack_is_routine_noise(true, &text) {
            return Ok(None);
        }
        let kind: String = kind
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(MAX_CLASS_LOG_TYPE_CHARS)
            .collect();
        let entry = ClassLogEntry {
            time: now.time.clone(),
            kind: if kind.is_empty() {
                "info".to_string()
            } else {
                kind
            },
            text,
        };
        let path = self.class_log_path(&room, &now.date);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Không tạo được thư mục nhật ký lớp '{}': {e}",
                    parent.display()
                )
            })?;
        }
        let line = [&entry.time, &entry.kind, &entry.text]
            .iter()
            .map(|f| escape_tsv_field(f))
            .collect::<Vec<_>>()
            .join("\t");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("Không mở được tệp nhật ký lớp '{}': {e}", path.display()))?;
        writeln!(file, "{line}").map_err(|e| format!("Không ghi được nhật ký lớp: {e}"))?;
        Ok(Some(entry))
    }

    /// UI-posted classroom-log lines for one room+date, in file order.
    pub fn list_class_log(&self, room: &str, date: &str) -> Result<Vec<ClassLogEntry>, String> {
        if !validate_date(date) {
            return Err(format!("Ngày không hợp lệ: '{date}' (cần YYYY-MM-DD)"));
        }
        Ok(read_class_log_file(&self.class_log_path(room, date)))
    }

    /// The full classroom log for one room+date as the UI renders it:
    /// server activity rows (connect/disconnect, commands, violations,
    /// acks — already noise-filtered when written) merged with the
    /// UI-posted lines, sorted by local time, capped at the last
    /// [`MAX_CLASS_LOG_ENTRIES`] lines. A UI line identical to a server
    /// line in the same second is dropped so an event the UI both
    /// rendered and the server recorded never shows twice after reload.
    pub fn class_log_entries(&self, room: &str, date: &str) -> Result<Vec<ClassLogEntry>, String> {
        let activity = self.list_activity(date)?;
        let mut entries =
            activity_to_class_log(activity.into_iter().filter(|e| e.room == room).collect());
        let server_keys: std::collections::HashSet<(String, String)> = entries
            .iter()
            .map(|e| (e.time.clone(), e.text.clone()))
            .collect();
        for entry in self.list_class_log(room, date)? {
            if !server_keys.contains(&(entry.time.clone(), entry.text.clone())) {
                entries.push(entry);
            }
        }
        // Stable sort: server lines keep their order before UI lines
        // stamped in the same second (the UI posts after the action).
        entries.sort_by(|a, b| a.time.cmp(&b.time));
        if entries.len() > MAX_CLASS_LOG_ENTRIES {
            entries.drain(..entries.len() - MAX_CLASS_LOG_ENTRIES);
        }
        Ok(entries)
    }

    pub fn attendance_csv(&self, date: &str) -> Result<Vec<u8>, String> {
        self.attendance_csv_for_room(date, None)
    }

    /// CSV of exactly the attendance view `list_attendance_for_room`
    /// returns for the same room filter (the Phòng column is always
    /// present, in both the current-room and all-rooms views).
    pub fn attendance_csv_for_room(
        &self,
        date: &str,
        room: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        Ok(attendance_csv_bytes(
            &self.list_attendance_for_room(date, room)?,
        ))
    }

    pub fn activity_csv(&self, date: &str) -> Result<Vec<u8>, String> {
        self.activity_csv_for_room(date, None)
    }

    pub fn activity_csv_for_room(&self, date: &str, room: Option<&str>) -> Result<Vec<u8>, String> {
        Ok(activity_csv_bytes(
            &self.list_activity_for_room(date, room)?,
        ))
    }
}

/// `<root>/<room>/<date>.tsv` for every room folder that has that day.
fn day_files(root: &Path, date: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(rooms) = fs::read_dir(root) {
        for room in rooms.flatten() {
            let path = room.path().join(format!("{date}.tsv"));
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}

/// Every `<root>/<room>/*.tsv` (used to locate a row by id for editing).
fn all_tsv_files(root: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(rooms) = fs::read_dir(root) {
        for room in rooms.flatten() {
            if let Ok(files) = fs::read_dir(room.path()) {
                for file in files.flatten() {
                    let path = file.path();
                    if path.extension().map(|e| e == "tsv").unwrap_or(false) {
                        paths.push(path);
                    }
                }
            }
        }
    }
    paths.sort();
    paths
}

fn read_attendance_file(path: &Path) -> Vec<AttendanceEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let f: Vec<String> = line.split('\t').map(unescape_tsv_field).collect();
            if f.len() != 11 {
                return None;
            }
            Some(AttendanceEntry {
                id: f[0].clone(),
                room: f[1].clone(),
                class_name: f[2].clone(),
                date: f[3].clone(),
                period: f[4].clone(),
                machine_id: f[5].clone(),
                machine_number: f[6].clone(),
                user_name: f[7].clone(),
                student_name: f[8].clone(),
                checked_at: f[9].clone(),
                updated_at: f[10].clone(),
            })
        })
        .collect()
}

fn write_attendance_file(path: &Path, entries: &[AttendanceEntry]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Không tạo được thư mục điểm danh '{}': {e}",
                parent.display()
            )
        })?;
    }
    let mut text = String::from(
        "# id\troom\tclass_name\tdate\tperiod\tmachine_id\tmachine_number\tuser_name\tstudent_name\tchecked_at\tupdated_at\n",
    );
    for e in entries {
        let fields = [
            &e.id,
            &e.room,
            &e.class_name,
            &e.date,
            &e.period,
            &e.machine_id,
            &e.machine_number,
            &e.user_name,
            &e.student_name,
            &e.checked_at,
            &e.updated_at,
        ];
        text.push_str(
            &fields
                .iter()
                .map(|f| escape_tsv_field(f))
                .collect::<Vec<_>>()
                .join("\t"),
        );
        text.push('\n');
    }
    // Atomic replace so a crash mid-write never truncates the day's list.
    let tmp = path.with_extension("tsv.tmp");
    fs::write(&tmp, text.as_bytes())
        .map_err(|e| format!("Không ghi được tệp điểm danh tạm: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("Không lưu được danh sách điểm danh: {e}"))?;
    Ok(())
}

fn read_activity_file(path: &Path) -> Vec<ActivityEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let f: Vec<String> = line.split('\t').map(unescape_tsv_field).collect();
            if f.len() != 7 {
                return None;
            }
            Some(ActivityEntry {
                at: f[0].clone(),
                room: f[1].clone(),
                machine_id: f[2].clone(),
                machine_number: f[3].clone(),
                student_name: f[4].clone(),
                kind: f[5].clone(),
                detail: f[6].clone(),
            })
        })
        .collect()
}

fn read_class_log_file(path: &Path) -> Vec<ClassLogEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let f: Vec<String> = line.split('\t').map(unescape_tsv_field).collect();
            if f.len() != 3 {
                return None;
            }
            Some(ClassLogEntry {
                time: f[0].clone(),
                kind: f[1].clone(),
                text: f[2].clone(),
            })
        })
        .collect()
}

/// Activity kinds that originate from the teacher (one row per reached
/// station in the activity log). In the classroom log they collapse
/// into a single line — sending a file to 30 machines is one event for
/// the teacher, not 30 identical lines — with a `(N máy)` suffix.
fn is_teacher_activity_kind(kind: &str) -> bool {
    matches!(
        kind,
        "teacher-command"
            | "teacher-message"
            | "send-file"
            | "send-folder"
            | "collect-request"
            | "exam-collect-request"
            | "exam-delete-request"
            | "lock"
            | "unlock"
            | "power-shutdown"
            | "power-restart"
            | "power-cancel"
            | "internet-lock"
            | "internet-unlock"
            | "rules"
            | "usb-lock"
            | "usb-unlock"
            | "chat-open"
            | "chat-close"
            | "checkin-request"
            | "checkin-cancel"
            | "hand-clear"
            | "wol"
            | "attendance-updated"
    )
}

/// Coarse UI log level for a server activity kind.
fn class_log_type_for_activity(kind: &str) -> &'static str {
    match kind {
        "ack-error" | "collect-error" | "exam-delete-error" | "usb-lock-error" | "violation"
        | "message-blocked" => "error",
        "hand-raise" | "need-help" | "disconnected" => "warn",
        "connected" | "checkin" | "collect" | "done" => "success",
        _ => "info",
    }
}

/// Map server activity rows to classroom-log lines (see
/// [`RecordsStore::class_log_entries`]). Student-origin rows keep a
/// `[Máy 07 · Tên]` identity prefix; teacher-origin rows collapse per
/// (time, kind, detail).
fn activity_to_class_log(activity: Vec<ActivityEntry>) -> Vec<ClassLogEntry> {
    let mut out: Vec<ClassLogEntry> = Vec::new();
    // (time, kind, detail) -> index in `out`, count of collapsed rows.
    let mut collapsed: std::collections::BTreeMap<(String, String, String), (usize, usize)> =
        std::collections::BTreeMap::new();
    for entry in activity {
        let time = entry.at.get(11..19).unwrap_or_default().to_string();
        if is_teacher_activity_kind(&entry.kind) {
            let key = (time.clone(), entry.kind.clone(), entry.detail.clone());
            if let Some((idx, count)) = collapsed.get_mut(&key) {
                *count += 1;
                let base = entry.detail.clone();
                out[*idx].text = format!("{base} ({count} máy)");
                continue;
            }
            collapsed.insert(key, (out.len(), 1));
            out.push(ClassLogEntry {
                time,
                kind: class_log_type_for_activity(&entry.kind).to_string(),
                text: entry.detail,
            });
        } else {
            let who = if !entry.machine_number.trim().is_empty() {
                format!("Máy {}", entry.machine_number.trim())
            } else {
                entry.machine_id.clone()
            };
            let name = entry.student_name.trim();
            let prefix = if who.is_empty() {
                String::new()
            } else if !name.is_empty() && !entry.detail.contains(name) {
                format!("[{who} · {name}] ")
            } else {
                format!("[{who}] ")
            };
            out.push(ClassLogEntry {
                time,
                kind: class_log_type_for_activity(&entry.kind).to_string(),
                text: format!("{prefix}{}", entry.detail),
            });
        }
    }
    out
}

fn csv_escape(raw: &str) -> String {
    // Neutralize spreadsheet formula injection from student-typed text.
    let guarded = if raw.starts_with(['\t', '\r'])
        || raw
            .trim_start_matches([' ', '\t'])
            .starts_with(['=', '+', '-', '@', '\t', '\r'])
    {
        format!("'{raw}")
    } else {
        raw.to_string()
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

fn csv_bytes(header: &str, rows: Vec<Vec<String>>) -> Vec<u8> {
    // UTF-8 BOM + CRLF so Excel opens Vietnamese text correctly.
    let mut out = vec![0xEF, 0xBB, 0xBF];
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(b"\r\n");
    for row in rows {
        let line = row
            .iter()
            .map(|f| csv_escape(f))
            .collect::<Vec<_>>()
            .join(",");
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out
}

pub fn attendance_csv_bytes(entries: &[AttendanceEntry]) -> Vec<u8> {
    csv_bytes(
        "Ngày,Phòng,Lớp,Tiết,Số máy,Mã máy,Tên đăng nhập Windows,Họ tên học sinh,Giờ điểm danh,Cập nhật lúc,ID",
        entries
            .iter()
            .map(|e| {
                vec![
                    e.date.clone(),
                    e.room.clone(),
                    e.class_name.clone(),
                    e.period.clone(),
                    e.machine_number.clone(),
                    e.machine_id.clone(),
                    e.user_name.clone(),
                    e.student_name.clone(),
                    e.checked_at.replace('T', " "),
                    e.updated_at.replace('T', " "),
                    e.id.clone(),
                ]
            })
            .collect(),
    )
}

/// Vietnamese label for an activity kind, used in the CSV export (the
/// JSON API keeps the machine-readable `kind`).
pub fn activity_kind_label(kind: &str) -> &str {
    match kind {
        "connected" => "Kết nối",
        "disconnected" => "Ngắt kết nối",
        "checkin" => "Điểm danh",
        "checkin-request" => "Yêu cầu điểm danh",
        "checkin-cancel" => "Hủy điểm danh",
        "attendance-updated" => "Giáo viên sửa điểm danh",
        "hand-raise" => "Giơ tay",
        "hand-lower" => "Hạ tay",
        "hand-clear" => "Giáo viên ghi nhận giơ tay",
        "need-help" => "Cần hỗ trợ",
        "done" => "Đã làm xong",
        "message" => "Tin nhắn học sinh",
        "message-blocked" => "Tin nhắn bị chặn (giao tiếp đang tắt)",
        "violation" => "Vi phạm quy tắc",
        "collect-request" => "Giáo viên thu bài",
        "exam-collect-request" => "Thu bài kiểm tra",
        "collect" => "Thu bài",
        "collect-error" => "Thu bài lỗi",
        "exam-delete-request" => "Xóa bài đã thu (kiểm tra)",
        "exam-delete-error" => "Xóa bài đã thu lỗi",
        "usb-lock" => "Khóa USB",
        "usb-unlock" => "Mở khóa USB",
        "usb-lock-error" => "Khóa USB lỗi",
        "send-file" => "Gửi bài/tệp",
        "send-folder" => "Gửi cả thư mục",
        "lock" => "Khóa màn hình",
        "unlock" => "Mở khóa màn hình",
        "power-shutdown" => "Tắt máy",
        "power-restart" => "Khởi động lại máy",
        "power-cancel" => "Hủy lệnh tắt/khởi động lại",
        "chat-open" => "Mở giao tiếp",
        "chat-close" => "Đóng giao tiếp",
        "internet-lock" => "Khóa Internet",
        "internet-unlock" => "Mở khóa Internet",
        "rules" => "Quy tắc lớp học",
        "teacher-command" => "Lệnh giáo viên",
        "teacher-message" => "Thông báo giáo viên",
        "wol" => "Bật máy qua mạng (Wake-on-LAN)",
        "ack" => "Máy học sinh xác nhận",
        "ack-error" => "Máy học sinh báo lỗi",
        other => other,
    }
}

pub fn activity_csv_bytes(entries: &[ActivityEntry]) -> Vec<u8> {
    csv_bytes(
        "Thời gian,Phòng,Số máy,Mã máy,Học sinh,Loại,Chi tiết",
        entries
            .iter()
            .map(|e| {
                vec![
                    e.at.replace('T', " "),
                    e.room.clone(),
                    e.machine_number.clone(),
                    e.machine_id.clone(),
                    e.student_name.clone(),
                    activity_kind_label(&e.kind).to_string(),
                    e.detail.clone(),
                ]
            })
            .collect(),
    )
}

/// Routine screenshot/stream/remote-input/bubble acks that must not enter
/// the activity log when they succeed (same markers as the classroom-log
/// filter). Failures are never noise: the teacher needs to see them.
pub fn ack_is_routine_noise(ok: bool, summary: &str) -> bool {
    if !ok {
        return false;
    }
    let lower = summary.to_lowercase();
    const NOISE_MARKERS: &[&str] = &[
        "chụp ảnh màn hình",
        "chụp và gửi ảnh",
        "ảnh màn hình jpeg",
        "chuyển chế độ ảnh",
        "requestthumb",
        "setstreammode",
        "refresh-thumb",
        "stream-mode",
        "remoteinput",
        "setbubble",
        "bong bóng giao tiếp",
        "điều khiển chuột",
        "điều khiển bàn phím",
        "di chuyển chuột",
        "nhấn nút chuột",
        "nhả nút chuột",
        "nhấp chuột",
        "cuộn chuột",
        "gõ phím",
        "nhấn phím",
        "nhả phím",
        "phím tắt",
        "remote input",
        "heartbeat",
        "ping",
    ];
    NOISE_MARKERS.iter().any(|m| lower.contains(m))
}

/// Classify one agent `ActionAck` for the activity log: `None` for
/// routine noise, otherwise `(kind, detail)`. Collect acks are enriched
/// by the caller (file count/folder) and do not pass through here.
pub fn ack_activity(ok: bool, summary: &str) -> Option<(&'static str, String)> {
    if ack_is_routine_noise(ok, summary) {
        return None;
    }
    let lower = summary.to_lowercase();
    let kind = if lower.contains("chế độ kiểm tra") && lower.contains("đã xóa") {
        if ok {
            "exam-delete-request"
        } else {
            "exam-delete-error"
        }
    } else if lower.contains("usb") {
        if !ok {
            "usb-lock-error"
        } else if lower.contains("mở khóa usb") {
            "usb-unlock"
        } else {
            "usb-lock"
        }
    } else if !ok {
        "ack-error"
    } else if lower.contains("mở khóa") {
        "unlock"
    } else if lower.contains("khóa màn hình") || lower.contains("đã khóa") {
        "lock"
    } else if lower.contains("tắt máy") {
        "power-shutdown"
    } else if lower.contains("khởi động lại") {
        "power-restart"
    } else if lower.contains("thu") && lower.contains("tệp") {
        "collect"
    } else if lower.contains("gửi tệp")
        || lower.contains("nhận tệp")
        || lower.contains("đã lưu tệp")
    {
        "send-file"
    } else if lower.contains("điểm danh") {
        "checkin"
    } else if lower.contains("internet") || lower.contains("cốc cốc") || lower.contains("quy tắc")
    {
        "rules"
    } else if lower.contains("ứng dụng") || lower.contains("desktop") {
        "teacher-command"
    } else if lower.contains("chiếu") || lower.contains("âm thanh") {
        "broadcast"
    } else if lower.contains("vi phạm") || lower.contains("cảnh báo") {
        "violation"
    } else {
        // Allowlist: unknown successful acks (mouse/key/routine) are
        // not important activity and must not flood the log.
        return None;
    };
    Some((kind, summary.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("qlpm_records_{tag}_{nanos}"))
    }

    fn at(date: &str, time: &str) -> LocalDateTime {
        LocalDateTime::new(date, time).unwrap()
    }

    #[test]
    fn checkin_upserts_same_machine_day_and_teacher_can_fix_name() {
        let dir = temp_dir("attendance");
        let store = RecordsStore::new(dir.clone());
        let first = store
            .record_checkin(
                "Phòng Tin học 1",
                "MAY01",
                "07",
                "HS07",
                "Nguyen Van A",
                "7A9",
                &at("2026-12-27", "08:58:00"),
            )
            .unwrap();
        assert_eq!(first.period, "Tiết 3 (sáng)");
        assert_eq!(first.checked_at, "2026-12-27T08:58:00");

        // Same machine re-checks in later with the corrected spelling:
        // one row, same id, first checked_at kept, updated_at moves.
        let again = store
            .record_checkin(
                "Phòng Tin học 1",
                "MAY01",
                "07",
                "HS07",
                "Nguyễn Văn A",
                "",
                &at("2026-12-27", "09:05:00"),
            )
            .unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.checked_at, first.checked_at);
        assert_eq!(again.updated_at, "2026-12-27T09:05:00");
        assert_eq!(
            again.class_name, "7A9",
            "blank re-check-in class keeps saved class"
        );
        assert_eq!(store.list_attendance("2026-12-27").unwrap().len(), 1);

        // Another machine + another room on the same date both list.
        store
            .record_checkin(
                "Phòng Tin học 1",
                "MAY02",
                "08",
                "HS08",
                "Trần Thị B",
                "7A9",
                &at("2026-12-27", "08:59:00"),
            )
            .unwrap();
        store
            .record_checkin(
                "Phòng Tin học 2",
                "MAY01",
                "01",
                "HS01",
                "Lê Văn C",
                "8A11",
                &at("2026-12-27", "13:02:00"),
            )
            .unwrap();
        assert_eq!(store.list_attendance("2026-12-27").unwrap().len(), 3);
        assert!(dir.join("DiemDanh/Phòng Tin học 1/2026-12-27.tsv").exists());

        // Teacher fixes a mistyped name/class by id...
        let fixed = store
            .update_attendance(
                &first.id,
                Some("Nguyễn Văn An"),
                Some("7A10"),
                &at("2026-12-27", "09:10:00"),
            )
            .unwrap();
        assert_eq!(fixed.student_name, "Nguyễn Văn An");
        assert_eq!(fixed.class_name, "7A10");
        // ...and a fresh store over the same dir (server restart) sees it.
        let reopened = RecordsStore::new(dir.clone());
        let listed = reopened.list_attendance("2026-12-27").unwrap();
        let row = listed.iter().find(|e| e.id == first.id).unwrap();
        assert_eq!(row.student_name, "Nguyễn Văn An");
        assert_eq!(row.class_name, "7A10");
        assert_eq!(row.machine_number, "07");
        assert_eq!(row.user_name, "HS07");

        // Bad updates are clear errors, never silent writes.
        assert!(store
            .update_attendance("khong-co", Some("X"), None, &at("2026-12-27", "09:11:00"))
            .is_err());
        assert!(store
            .update_attendance(&first.id, Some("  "), None, &at("2026-12-27", "09:11:00"))
            .is_err());
        assert!(store
            .update_attendance(&first.id, None, None, &at("2026-12-27", "09:11:00"))
            .is_err());
        assert!(store.list_attendance("2026-02-30").is_err());
        assert!(store.list_attendance("../../etc").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn room_filter_scopes_attendance_activity_and_csv() {
        let dir = temp_dir("room-filter");
        let store = RecordsStore::new(dir.clone());
        let room1 = store
            .record_checkin(
                "Phòng Tin 1",
                "MAY01",
                "01",
                "HS01",
                "Nguyễn Văn A",
                "7A9",
                &at("2026-12-27", "07:01:00"),
            )
            .unwrap();
        let room2 = store
            .record_checkin(
                "Phòng Tin 2",
                "MAY01",
                "01",
                "HS01",
                "Trần Thị B",
                "8A11",
                &at("2026-12-27", "07:02:00"),
            )
            .unwrap();
        for (room, detail) in [
            ("Phòng Tin 1", "Giơ tay phòng 1"),
            ("Phòng Tin 2", "Giơ tay phòng 2"),
        ] {
            store
                .append_activity(&ActivityEntry {
                    at: "2026-12-27T07:03:00".into(),
                    room: room.into(),
                    machine_id: "MAY01".into(),
                    machine_number: "01".into(),
                    student_name: String::new(),
                    kind: "hand-raise".into(),
                    detail: detail.into(),
                })
                .unwrap();
        }

        // One room only / every room / unknown room (never widens).
        let only1 = store
            .list_attendance_for_room("2026-12-27", Some("Phòng Tin 1"))
            .unwrap();
        assert_eq!(only1.len(), 1);
        assert_eq!(only1[0].id, room1.id);
        assert_eq!(only1[0].room, "Phòng Tin 1");
        assert_eq!(
            store
                .list_attendance_for_room("2026-12-27", None)
                .unwrap()
                .len(),
            2
        );
        assert!(store
            .list_attendance_for_room("2026-12-27", Some("Phòng không có"))
            .unwrap()
            .is_empty());
        assert!(store
            .list_attendance_for_room("2026-12-27", Some(""))
            .unwrap()
            .is_empty());
        let log1 = store
            .list_activity_for_room("2026-12-27", Some("Phòng Tin 1"))
            .unwrap();
        assert_eq!(log1.len(), 1);
        assert_eq!(log1[0].detail, "Giơ tay phòng 1");
        assert_eq!(
            store
                .list_activity_for_room("2026-12-27", None)
                .unwrap()
                .len(),
            2
        );

        // CSV follows the same filter and always carries the Phòng column.
        let csv1 = String::from_utf8(
            store
                .attendance_csv_for_room("2026-12-27", Some("Phòng Tin 1"))
                .unwrap()[3..]
                .to_vec(),
        )
        .unwrap();
        assert!(csv1.starts_with("Ngày,Phòng,"), "{csv1}");
        assert!(
            csv1.contains("Nguyễn Văn A") && !csv1.contains("Trần Thị B"),
            "{csv1}"
        );
        let csv_all = String::from_utf8(
            store.attendance_csv_for_room("2026-12-27", None).unwrap()[3..].to_vec(),
        )
        .unwrap();
        assert!(
            csv_all.contains("Phòng Tin 1") && csv_all.contains("Phòng Tin 2"),
            "{csv_all}"
        );
        let log_csv1 = String::from_utf8(
            store
                .activity_csv_for_room("2026-12-27", Some("Phòng Tin 1"))
                .unwrap()[3..]
                .to_vec(),
        )
        .unwrap();
        assert!(log_csv1.starts_with("Thời gian,Phòng,"), "{log_csv1}");
        assert!(!log_csv1.contains("Giơ tay phòng 2"), "{log_csv1}");

        // Editing by id still works for a row seen in the all-rooms
        // view (and in its own room view afterwards).
        let fixed = store
            .update_attendance(
                &room2.id,
                Some("Trần Thị Bình"),
                None,
                &at("2026-12-27", "07:10:00"),
            )
            .unwrap();
        assert_eq!(fixed.room, "Phòng Tin 2");
        let only2 = store
            .list_attendance_for_room("2026-12-27", Some("Phòng Tin 2"))
            .unwrap();
        assert_eq!(only2[0].student_name, "Trần Thị Bình");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn attendance_and_activity_csv_have_bom_and_escape_fields() {
        let dir = temp_dir("csv");
        let store = RecordsStore::new(dir.clone());
        store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "=Nguyễn, \"Văn\" A",
                "7A9",
                &at("2026-12-27", "07:01:00"),
            )
            .unwrap();
        let csv = store.attendance_csv("2026-12-27").unwrap();
        assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF], "UTF-8 BOM for Excel");
        let text = String::from_utf8(csv[3..].to_vec()).unwrap();
        assert!(text.starts_with("Ngày,Phòng,Lớp,Tiết,"), "{text}");
        assert!(text.contains("Tiết 1 (sáng)"), "{text}");
        // Formula-injection guard + quote/comma escaping.
        assert!(text.contains("\"'=Nguyễn, \"\"Văn\"\" A\""), "{text}");

        store
            .append_activity(&ActivityEntry {
                at: "2026-12-27T07:02:00".into(),
                room: "Phòng 1".into(),
                machine_id: "MAY01".into(),
                machine_number: "07".into(),
                student_name: "Nguyễn Văn A (7A9)".into(),
                kind: "hand-raise".into(),
                detail: "✋ Giơ tay".into(),
            })
            .unwrap();
        // Tab/newline inside a detail can never split the TSV row.
        store
            .append_activity(&ActivityEntry {
                at: "2026-12-27T07:03:00".into(),
                room: "Phòng 1".into(),
                machine_id: "MAY01".into(),
                machine_number: "07".into(),
                student_name: "Nguyễn Văn A (7A9)".into(),
                kind: "message".into(),
                detail: "dòng 1\tdòng 2\n=SUM(A1)".into(),
            })
            .unwrap();
        let reopened = RecordsStore::new(dir.clone());
        let entries = reopened.list_activity("2026-12-27").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].detail, "dòng 1\tdòng 2\n=SUM(A1)");
        let csv = reopened.activity_csv("2026-12-27").unwrap();
        assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(csv[3..].to_vec()).unwrap();
        assert!(text.contains("Giơ tay"), "{text}");
        assert!(dir.join("NhatKyHoatDong/Phòng 1/2026-12-27.tsv").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn class_log_persists_merges_server_events_and_filters_noise() {
        let dir = temp_dir("classlog");
        let store = RecordsStore::new(dir.clone());
        let room = "Phòng Tin học 1";

        // Sự kiện server tự sinh nằm trong activity log.
        for (at, machine, number, kind, detail) in [
            (
                "2026-12-27T07:01:00",
                "MAY01",
                "01",
                "connected",
                "Kết nối và xác thực thành công.",
            ),
            (
                "2026-12-27T07:02:00",
                "MAY01",
                "01",
                "send-file",
                "Giáo viên gửi tệp 'De.txt' vào thư mục 'BaiTap' (10 bytes)",
            ),
            (
                "2026-12-27T07:02:00",
                "MAY02",
                "02",
                "send-file",
                "Giáo viên gửi tệp 'De.txt' vào thư mục 'BaiTap' (10 bytes)",
            ),
            (
                "2026-12-27T07:03:00",
                "MAY01",
                "01",
                "violation",
                "Vi phạm quy tắc: game",
            ),
        ] {
            store
                .append_activity(&ActivityEntry {
                    at: at.into(),
                    room: room.into(),
                    machine_id: machine.into(),
                    machine_number: number.into(),
                    student_name: String::new(),
                    kind: kind.into(),
                    detail: detail.into(),
                })
                .unwrap();
        }
        // Dòng giao diện POST lên; nhiễu chụp ảnh bị lọc, không ghi file.
        let stored = store
            .append_class_log(
                room,
                "info",
                "Giáo viên mở panel gửi bài",
                &at("2026-12-27", "07:02:30"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(stored.time, "07:02:30");
        assert!(store
            .append_class_log(
                room,
                "info",
                "Đã chụp và gửi ảnh màn hình 320x180 JPEG",
                &at("2026-12-27", "07:02:40")
            )
            .unwrap()
            .is_none());
        assert!(store
            .append_class_log(room, "info", "  ", &at("2026-12-27", "07:02:50"))
            .is_err());
        assert!(dir
            .join("NhatKyLop/Phòng Tin học 1/2026-12-27.tsv")
            .exists());

        // Store mới trên cùng thư mục (reload/khởi động lại server) đọc
        // lại đủ: server + UI, đúng thứ tự giờ, lệnh gửi 2 máy gộp 1 dòng.
        let reopened = RecordsStore::new(dir.clone());
        let entries = reopened.class_log_entries(room, "2026-12-27").unwrap();
        let texts: Vec<&str> = entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(entries.len(), 4, "{texts:?}");
        assert_eq!(entries[0].time, "07:01:00");
        assert_eq!(entries[0].kind, "success");
        assert!(entries[0].text.contains("[Máy 01]"), "{}", entries[0].text);
        assert!(entries[1].text.contains("(2 máy)"), "{}", entries[1].text);
        assert_eq!(entries[2].text, "Giáo viên mở panel gửi bài");
        assert_eq!(entries[3].kind, "error");
        // Phòng khác không lẫn dòng.
        assert!(reopened
            .class_log_entries("Phòng khác", "2026-12-27")
            .unwrap()
            .is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkin_in_later_period_same_day_keeps_earlier_row() {
        let dir = temp_dir("periods");
        let store = RecordsStore::new(dir.clone());
        // Tiết 3 sáng: học sinh A ngồi MAY01.
        let first = store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "Nguyễn Văn A",
                "7A9",
                &at("2026-12-27", "08:58:00"),
            )
            .unwrap();
        assert_eq!(first.period, "Tiết 3 (sáng)");
        // Tiết 4 sáng cùng ngày, cùng máy, học sinh khác: dòng mới,
        // không ghi đè điểm danh tiết trước.
        let second = store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "Trần Thị B",
                "8A11",
                &at("2026-12-27", "09:50:00"),
            )
            .unwrap();
        assert_eq!(second.period, "Tiết 4 (sáng)");
        assert_ne!(second.id, first.id);
        let rows = store.list_attendance("2026-12-27").unwrap();
        assert_eq!(rows.len(), 2);
        let kept = rows.iter().find(|e| e.id == first.id).unwrap();
        assert_eq!(kept.student_name, "Nguyễn Văn A");
        assert_eq!(kept.class_name, "7A9");
        assert_eq!(kept.checked_at, "2026-12-27T08:58:00");
        // Điểm danh lại trong cùng tiết 4 vẫn cập nhật dòng tiết 4.
        let again = store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "Trần Thị Bích",
                "8A11",
                &at("2026-12-27", "09:55:00"),
            )
            .unwrap();
        assert_eq!(again.id, second.id);
        assert_eq!(store.list_attendance("2026-12-27").unwrap().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_attendance_file_stays_readable_and_editable() {
        // File do bản cũ ghi: một dòng/máy/ngày, id cũ không gồm period.
        let dir = temp_dir("legacy");
        let room_dir = dir.join("DiemDanh").join("Phòng 1");
        fs::create_dir_all(&room_dir).unwrap();
        fs::write(
            room_dir.join("2026-12-27.tsv"),
            "# id\troom\tclass_name\tdate\tperiod\tmachine_id\tmachine_number\tuser_name\tstudent_name\tchecked_at\tupdated_at\n\
             legacyid12345678\tPhòng 1\t7A9\t2026-12-27\tTiết 3 (sáng)\tMAY01\t07\tHS07\tNguyễn Văn A\t2026-12-27T08:58:00\t2026-12-27T08:58:00\n",
        )
        .unwrap();
        let store = RecordsStore::new(dir.clone());
        let rows = store.list_attendance("2026-12-27").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "legacyid12345678");
        // Điểm danh lại đúng tiết cũ: cập nhật dòng cũ, giữ nguyên id cũ.
        let again = store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "Nguyễn Văn An",
                "7A9",
                &at("2026-12-27", "09:05:00"),
            )
            .unwrap();
        assert_eq!(again.id, "legacyid12345678");
        assert_eq!(again.checked_at, "2026-12-27T08:58:00");
        // Giáo viên sửa theo id cũ vẫn được.
        let fixed = store
            .update_attendance(
                "legacyid12345678",
                Some("Nguyễn Văn Anh"),
                None,
                &at("2026-12-27", "09:10:00"),
            )
            .unwrap();
        assert_eq!(fixed.student_name, "Nguyễn Văn Anh");
        // Tiết sau tạo dòng mới, dòng cũ còn nguyên.
        store
            .record_checkin(
                "Phòng 1",
                "MAY01",
                "07",
                "HS07",
                "Trần Thị B",
                "8A11",
                &at("2026-12-27", "09:50:00"),
            )
            .unwrap();
        assert_eq!(store.list_attendance("2026-12-27").unwrap().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn room_dir_component_avoids_windows_device_names() {
        for room in [
            "CON", "con", "NUL", "COM1", "com9.txt", "LPT1", "AUX", "PRN",
        ] {
            let component = room_dir_component(room);
            assert!(
                component.starts_with('_'),
                "phòng {room:?} -> {component:?} vẫn trùng tên thiết bị Windows"
            );
            assert!(!is_windows_reserved_name(&component));
        }
        assert_eq!(room_dir_component("Phòng Tin học 1"), "Phòng Tin học 1");
        assert_eq!(room_dir_component("COM10"), "COM10");
        assert_eq!(room_dir_component("Console"), "Console");
    }

    #[test]
    fn period_inference_and_date_validation() {
        assert_eq!(period_for_time(6, 45), "Tiết 1 (sáng)"); // 15' early
        assert_eq!(period_for_time(7, 44), "Tiết 1 (sáng)");
        assert_eq!(period_for_time(7, 50), "Tiết 2 (sáng)");
        assert_eq!(period_for_time(8, 45), "Tiết 3 (sáng)"); // break, early
        assert_eq!(period_for_time(11, 19), "Tiết 5 (sáng)");
        assert_eq!(period_for_time(12, 0), ""); // lunch: no guess
        assert_eq!(period_for_time(13, 0), "Tiết 1 (chiều)");
        assert_eq!(period_for_time(17, 19), "Tiết 5 (chiều)");
        assert_eq!(period_for_time(19, 30), "");
        assert!(validate_date("2026-12-27"));
        assert!(validate_date("2024-02-29"));
        assert!(!validate_date("2026-02-29"));
        assert!(!validate_date("27-12-2026"));
        assert!(!validate_date("2026-13-01"));
    }

    #[test]
    fn ack_activity_filters_routine_noise_but_keeps_meaningful_events() {
        // Normal screenshot/stream/remote-input/bubble acks: not logged.
        assert!(ack_activity(
            true,
            "Đã chụp và gửi ảnh màn hình 320x180 JPEG (1234 bytes)"
        )
        .is_none());
        assert!(ack_activity(true, "Đã chuyển chế độ ảnh sang HD 1280x720").is_none());
        assert!(ack_activity(true, "RequestThumb ok").is_none());
        assert!(ack_activity(true, "RemoteInput: di chuyển chuột").is_none());
        assert!(ack_activity(true, "SetBubble: bong bóng giao tiếp đã cập nhật").is_none());
        // Failures and meaningful results are logged with a kind.
        assert_eq!(
            ack_activity(false, "Chụp ảnh màn hình thất bại").unwrap().0,
            "ack-error"
        );
        assert_eq!(ack_activity(true, "Đã khóa màn hình").unwrap().0, "lock");
        assert_eq!(
            ack_activity(true, "Đã mở khóa màn hình").unwrap().0,
            "unlock"
        );
        assert_eq!(
            ack_activity(true, "Sẽ tắt máy sau 10 giây").unwrap().0,
            "power-shutdown"
        );
        assert_eq!(
            ack_activity(true, "Đã thu 3 tệp (100 bytes)").unwrap().0,
            "collect"
        );
    }
}
