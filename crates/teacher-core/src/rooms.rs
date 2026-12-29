//! Persistent multi-room profiles for the teacher server.
//!
//! A teacher who moves between computer labs (Phòng Tin học 1, Phòng Tin
//! học 2, ...) keeps one profile per lab: room name + the PBKDF2-derived
//! room key. The teacher-chosen room *code* itself is never stored, never
//! returned by the HTTP API and never shown again — only the derived key
//! (the same value `teacher_config.conf` already held) is persisted, in
//! `teacher_rooms.conf` next to the executable.
//!
//! Migration: when `teacher_rooms.conf` does not exist yet but the legacy
//! `teacher_config.conf` has a room name + key, that room becomes the
//! first (active) profile so installed student machines keep connecting.
//! The legacy file is kept and re-synced to the active profile on every
//! change, so an older build started from the same folder still finds the
//! room that was active last.

use qlpm_common::crypto::{hex_encode, random_bytes};
use qlpm_common::discovery::{derive_room_key, validate_room_code};
use std::path::{Path, PathBuf};

pub const ROOMS_FILE_NAME: &str = "teacher_rooms.conf";
pub const MAX_ROOMS: usize = 32;
pub const MAX_ROOM_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomProfile {
    pub id: String,
    pub name: String,
    /// PBKDF2-derived room key (never the teacher-chosen code).
    pub derived_key: String,
}

/// Profile as exposed to the teacher UI: id + name + active flag only.
/// Deliberately has no key/code field, so it cannot leak by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomSummary {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct RoomStore {
    path: PathBuf,
    legacy_config_path: Option<PathBuf>,
    profiles: Vec<RoomProfile>,
    active_id: String,
}

pub fn validate_room_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Thầy nhập Tên phòng giúp em, ví dụ: Phòng Tin học 1.".to_string());
    }
    if name.chars().count() > MAX_ROOM_NAME_CHARS {
        return Err(format!(
            "Tên phòng quá dài: tối đa {MAX_ROOM_NAME_CHARS} ký tự."
        ));
    }
    // '|' would corrupt the plain room announcement students scan for;
    // control characters corrupt the config file / UI.
    if name.chars().any(|c| c.is_control() || c == '|') {
        return Err("Tên phòng không được chứa ký tự '|' hoặc ký tự điều khiển.".to_string());
    }
    Ok(name.to_string())
}

fn validate_derived_key(key: &str) -> Result<String, String> {
    let key = key.trim();
    if key.eq_ignore_ascii_case("phongmay") || key.chars().count() < 24 {
        return Err(
            "Khóa phòng đã lưu không hợp lệ (quá ngắn hoặc là giá trị mặc định cũ).".to_string(),
        );
    }
    if key.chars().any(|c| c.is_control()) {
        return Err("Khóa phòng đã lưu chứa ký tự điều khiển không hợp lệ.".to_string());
    }
    Ok(key.to_string())
}

fn new_room_id() -> String {
    hex_encode(&random_bytes(8))
}

// --- file format -------------------------------------------------------
// # QLPM-AI room profiles ...
// active_id=<id>
// [room]
// id=<id>
// name=<escaped>
// derived_key=<escaped>
//
// Values are backslash-escaped (\\, \n, \r, \=) so room names may contain
// '=' and other punctuation without corrupting the parse.

fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '=' => out.push_str("\\="),
            _ => out.push(c),
        }
    }
    out
}

fn unescape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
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

impl RoomStore {
    /// Load profiles from `path`. When the file does not exist and
    /// `legacy` (room name + derived key from `teacher_config.conf`) is
    /// given, migrate it as the first active profile and persist.
    /// When neither exists, returns an empty store (first-run setup in
    /// the caller creates the first profile).
    pub fn load_or_migrate(
        path: PathBuf,
        legacy_config_path: Option<PathBuf>,
        legacy: Option<(String, String)>,
    ) -> Result<Self, String> {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let mut store = Self::parse(path, legacy_config_path, &text)?;
                if store.profiles.is_empty() {
                    // File exists but holds no room (e.g. truncated by a
                    // crash before the first save finished): fall back to
                    // the legacy room instead of losing it.
                    if let Some((name, key)) = legacy {
                        store.push_migrated(name, key)?;
                        store.save()?;
                    }
                }
                Ok(store)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut store = RoomStore {
                    path,
                    legacy_config_path,
                    profiles: Vec::new(),
                    active_id: String::new(),
                };
                if let Some((name, key)) = legacy {
                    store.push_migrated(name, key)?;
                    store.save()?;
                }
                Ok(store)
            }
            Err(e) => Err(format!(
                "Không đọc được tệp hồ sơ phòng '{}': {e}",
                path.display()
            )),
        }
    }

    fn push_migrated(&mut self, name: String, key: String) -> Result<(), String> {
        let profile = RoomProfile {
            id: new_room_id(),
            name: validate_room_name(&name)?,
            derived_key: validate_derived_key(&key)?,
        };
        self.active_id = profile.id.clone();
        self.profiles.push(profile);
        Ok(())
    }

    fn parse(
        path: PathBuf,
        legacy_config_path: Option<PathBuf>,
        text: &str,
    ) -> Result<Self, String> {
        let mut profiles: Vec<RoomProfile> = Vec::new();
        let mut active_id = String::new();
        let mut current: Option<(String, String, String)> = None; // id, name, key

        let flush = |current: &mut Option<(String, String, String)>,
                     profiles: &mut Vec<RoomProfile>|
         -> Result<(), String> {
            if let Some((id, name, key)) = current.take() {
                if id.is_empty() || name.is_empty() || key.is_empty() {
                    return Err(format!(
                        "Tệp hồ sơ phòng '{}' bị hỏng (một phòng thiếu id/tên/khóa). Thầy giữ nguyên tệp và báo em kiểm tra, đừng xóa vội.",
                        path.display()
                    ));
                }
                profiles.push(RoomProfile {
                    id,
                    name: validate_room_name(&name)?,
                    derived_key: validate_derived_key(&key)?,
                });
            }
            Ok(())
        };

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line == "[room]" {
                flush(&mut current, &mut profiles)?;
                current = Some((String::new(), String::new(), String::new()));
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!(
                    "Tệp hồ sơ phòng '{}' bị hỏng (dòng không hợp lệ). Thầy giữ nguyên tệp và báo em kiểm tra.",
                    path.display()
                ));
            };
            let (key, value) = (key.trim(), unescape_value(value.trim()));
            match (&mut current, key) {
                (None, "active_id") => active_id = value,
                (Some(cur), "id") => cur.0 = value,
                (Some(cur), "name") => cur.1 = value,
                (Some(cur), "derived_key") => cur.2 = value,
                // Unknown keys are ignored for forward compatibility.
                _ => {}
            }
        }
        flush(&mut current, &mut profiles)?;

        if profiles.len() > MAX_ROOMS {
            return Err(format!(
                "Tệp hồ sơ phòng có quá {MAX_ROOMS} phòng; thầy xóa bớt phòng không dùng nữa."
            ));
        }
        // Duplicate ids/names would make selection ambiguous: refuse to
        // guess, keep the file untouched for manual repair.
        for i in 0..profiles.len() {
            for j in (i + 1)..profiles.len() {
                if profiles[i].id == profiles[j].id
                    || profiles[i].name.to_lowercase() == profiles[j].name.to_lowercase()
                {
                    return Err(format!(
                        "Tệp hồ sơ phòng '{}' có hai phòng trùng tên hoặc trùng id ('{}'). Thầy giữ nguyên tệp và báo em kiểm tra.",
                        path.display(),
                        profiles[i].name
                    ));
                }
            }
        }
        if !profiles.iter().any(|p| p.id == active_id) {
            active_id = profiles.first().map(|p| p.id.clone()).unwrap_or_default();
        }
        Ok(RoomStore {
            path,
            legacy_config_path,
            profiles,
            active_id,
        })
    }

    fn serialize(&self) -> String {
        let mut out = String::from(
            "# QLPM-AI room profiles (teacher_rooms.conf)\n\
             # Moi phong: ten phong + khoa dan xuat tu ma phong (khong luu ma phong goc).\n\
             # Dung sua tay khi QLPM-AI dang chay; sua trong giao dien giam sat.\n",
        );
        out.push_str(&format!("active_id={}\n", escape_value(&self.active_id)));
        for p in &self.profiles {
            out.push_str("[room]\n");
            out.push_str(&format!("id={}\n", escape_value(&p.id)));
            out.push_str(&format!("name={}\n", escape_value(&p.name)));
            out.push_str(&format!("derived_key={}\n", escape_value(&p.derived_key)));
        }
        out
    }

    /// Persist atomically (tmp + rename) and re-sync the legacy
    /// `teacher_config.conf` to the active profile.
    pub fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).map_err(|e| {
                    format!(
                        "Không tạo được thư mục chứa hồ sơ phòng '{}': {e}",
                        dir.display()
                    )
                })?;
            }
        }
        let tmp = self.path.with_extension("conf.tmp");
        std::fs::write(&tmp, self.serialize()).map_err(|e| {
            format!(
                "Không ghi được tệp hồ sơ phòng '{}': {e}",
                self.path.display()
            )
        })?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!(
                "Không lưu được tệp hồ sơ phòng '{}': {e}",
                self.path.display()
            )
        })?;
        if let (Some(legacy_path), Some(active)) = (&self.legacy_config_path, self.active()) {
            // Best-effort downgrade compatibility; the rooms file above is
            // the source of truth, so a legacy sync failure must not fail
            // the room operation itself.
            let content = format!(
                "# QLPM-AI teacher configuration\n# Ten phong va khoa dan xuat tu ma phong do giao vien tu chon.\n# (Dong bo tu phong dang chon trong teacher_rooms.conf)\nroom_name={}\nroom_secret={}\n",
                active.name, active.derived_key
            );
            let _ = std::fs::write(legacy_path, content);
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    pub fn active(&self) -> Option<&RoomProfile> {
        self.profiles.iter().find(|p| p.id == self.active_id)
    }

    pub fn active_id(&self) -> &str {
        &self.active_id
    }

    pub fn summaries(&self) -> Vec<RoomSummary> {
        self.profiles
            .iter()
            .map(|p| RoomSummary {
                id: p.id.clone(),
                name: p.name.clone(),
                active: p.id == self.active_id,
            })
            .collect()
    }

    fn check_name_available(&self, name: &str, except_id: Option<&str>) -> Result<(), String> {
        let wanted = name.to_lowercase();
        if self
            .profiles
            .iter()
            .any(|p| Some(p.id.as_str()) != except_id && p.name.to_lowercase() == wanted)
        {
            return Err(format!(
                "Đã có phòng tên '{name}'. Thầy đặt tên khác để máy học sinh quét phòng không bị nhầm."
            ));
        }
        Ok(())
    }

    /// Create a profile from a teacher-chosen name + code. Only the
    /// derived key is kept; the code is dropped after derivation.
    /// Does not switch the active room (the teacher clicks the room to
    /// switch, so creating a profile never disconnects a live class).
    pub fn create(&mut self, name: &str, code: &str) -> Result<RoomSummary, String> {
        let name = validate_room_name(name)?;
        validate_room_code(code)?;
        self.check_name_available(&name, None)?;
        if self.profiles.len() >= MAX_ROOMS {
            return Err(format!(
                "Đã đủ {MAX_ROOMS} phòng; thầy xóa bớt phòng không dùng nữa."
            ));
        }
        // PBKDF2 (600k rounds) — intentionally expensive, run it before
        // mutating so a failure leaves the store untouched.
        let derived_key = derive_room_key(&name, code);
        self.create_with_key(name, derived_key)
    }

    /// Create with an already-derived key (first-run setup keeping a
    /// legacy key, terminal-mode generated key, tests).
    pub fn create_with_key(
        &mut self,
        name: String,
        derived_key: String,
    ) -> Result<RoomSummary, String> {
        let name = validate_room_name(&name)?;
        let derived_key = validate_derived_key(&derived_key)?;
        self.check_name_available(&name, None)?;
        if self.profiles.len() >= MAX_ROOMS {
            return Err(format!(
                "Đã đủ {MAX_ROOMS} phòng; thầy xóa bớt phòng không dùng nữa."
            ));
        }
        let backup = (self.profiles.clone(), self.active_id.clone());
        let profile = RoomProfile {
            id: new_room_id(),
            name,
            derived_key,
        };
        let summary = RoomSummary {
            id: profile.id.clone(),
            name: profile.name.clone(),
            active: self.profiles.is_empty(),
        };
        if self.profiles.is_empty() {
            self.active_id = profile.id.clone();
        }
        self.profiles.push(profile);
        if let Err(e) = self.save() {
            (self.profiles, self.active_id) = backup;
            return Err(e);
        }
        Ok(summary)
    }

    /// Edit a profile. `code: None`/empty keeps the current derived key,
    /// which is only valid when the name is unchanged: the derived key is
    /// bound to the room name, so renaming requires re-entering the code
    /// (students then pick the new name and type the same code).
    /// Returns the summary plus whether the *active* room changed (the
    /// caller must then switch the running server, disconnecting the old
    /// room's stations).
    pub fn edit(
        &mut self,
        id: &str,
        name: &str,
        code: Option<&str>,
    ) -> Result<(RoomSummary, bool), String> {
        let name = validate_room_name(name)?;
        let idx = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| "Không thấy phòng cần sửa (có thể đã bị xóa).".to_string())?;
        self.check_name_available(&name, Some(id))?;
        let code = code.map(str::trim).filter(|c| !c.is_empty());
        let name_changed = self.profiles[idx].name != name;
        let new_key = match code {
            Some(code) => {
                validate_room_code(code)?;
                Some(derive_room_key(&name, code))
            }
            None => {
                if name_changed {
                    return Err(
                        "Đổi tên phòng cần nhập lại mã phòng (kèm xác nhận) vì khóa phòng gắn với tên phòng. Máy học sinh sẽ chọn tên mới và nhập mã đó."
                            .to_string(),
                    );
                }
                None
            }
        };
        let backup = (self.profiles.clone(), self.active_id.clone());
        let key_changed = new_key
            .as_ref()
            .map(|k| *k != self.profiles[idx].derived_key)
            .unwrap_or(false);
        self.profiles[idx].name = name;
        if let Some(key) = new_key {
            self.profiles[idx].derived_key = key;
        }
        if let Err(e) = self.save() {
            (self.profiles, self.active_id) = backup;
            return Err(e);
        }
        let summary = RoomSummary {
            id: self.profiles[idx].id.clone(),
            name: self.profiles[idx].name.clone(),
            active: self.profiles[idx].id == self.active_id,
        };
        let active_changed = summary.active && (name_changed || key_changed);
        Ok((summary, active_changed))
    }

    /// Delete a profile. The last remaining room cannot be deleted.
    /// Returns the new active profile when the deleted room was active
    /// (caller switches the server to it), otherwise `None`.
    pub fn delete(&mut self, id: &str) -> Result<Option<RoomProfile>, String> {
        let idx = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| "Không thấy phòng cần xóa (có thể đã bị xóa).".to_string())?;
        if self.profiles.len() <= 1 {
            return Err("Không xóa được phòng duy nhất còn lại. Thầy tạo phòng mới trước rồi mới xóa phòng này.".to_string());
        }
        let backup = (self.profiles.clone(), self.active_id.clone());
        let was_active = self.profiles[idx].id == self.active_id;
        self.profiles.remove(idx);
        let new_active = if was_active {
            self.active_id = self.profiles[0].id.clone();
            Some(self.profiles[0].clone())
        } else {
            None
        };
        if let Err(e) = self.save() {
            (self.profiles, self.active_id) = backup;
            return Err(e);
        }
        Ok(new_active)
    }

    /// Mark a profile active and persist. Returns the profile so the
    /// caller can switch the running server to it without a restart.
    pub fn select(&mut self, id: &str) -> Result<RoomProfile, String> {
        let profile = self
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| "Không thấy phòng cần chọn (có thể đã bị xóa).".to_string())?;
        if self.active_id != id {
            let backup = self.active_id.clone();
            self.active_id = id.to_string();
            if let Err(e) = self.save() {
                self.active_id = backup;
                return Err(e);
            }
        }
        Ok(profile)
    }
}

pub fn rooms_path_beside(exe_dir: &Path) -> PathBuf {
    exe_dir.join(ROOMS_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_rooms_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const KEY1: &str = "derived-key-phong-1-0123456789abcdef";
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";

    #[test]
    fn migrates_legacy_room_as_first_active_profile() {
        let dir = temp_dir("migrate");
        let rooms = dir.join(ROOMS_FILE_NAME);
        let legacy = dir.join("teacher_config.conf");
        std::fs::write(
            &legacy,
            format!("room_name=Phòng Tin học 1\nroom_secret={KEY1}\n"),
        )
        .unwrap();

        let store = RoomStore::load_or_migrate(
            rooms.clone(),
            Some(legacy.clone()),
            Some(("Phòng Tin học 1".into(), KEY1.into())),
        )
        .unwrap();
        assert_eq!(store.summaries().len(), 1);
        assert_eq!(store.active().unwrap().name, "Phòng Tin học 1");
        assert_eq!(store.active().unwrap().derived_key, KEY1);
        assert!(rooms.exists(), "migration persists the rooms file");

        // Reload: rooms file wins, legacy argument is ignored.
        let again = RoomStore::load_or_migrate(
            rooms,
            Some(legacy),
            Some(("Phòng Khác".into(), KEY2.into())),
        )
        .unwrap();
        assert_eq!(again.active().unwrap().name, "Phòng Tin học 1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_select_edit_delete_roundtrip_without_storing_code() {
        let dir = temp_dir("crud");
        let rooms = dir.join(ROOMS_FILE_NAME);
        let legacy = dir.join("teacher_config.conf");
        let mut store = RoomStore::load_or_migrate(
            rooms.clone(),
            Some(legacy.clone()),
            Some(("Phòng Tin học 1".into(), KEY1.into())),
        )
        .unwrap();

        // Create derives the key; the code itself is nowhere on disk.
        let created = store.create("Phòng Tin học 2", "phongtin2-2026").unwrap();
        assert!(!created.active, "creating must not switch the live room");
        let on_disk = std::fs::read_to_string(&rooms).unwrap();
        assert!(
            !on_disk.contains("phongtin2-2026"),
            "code must never be stored"
        );
        assert!(on_disk.contains(&derive_room_key("Phòng Tin học 2", "phongtin2-2026")));
        // Duplicate name (any case) and weak code are refused.
        assert!(store.create("phòng tin học 2", "phongtin2-2026").is_err());
        assert!(store.create("Phòng Tin học 3", "ngan").is_err());
        assert!(store.create("Phòng | xấu", "phongtin3-2026").is_err());

        // Select switches active + persists + syncs legacy config.
        let profile = store.select(&created.id).unwrap();
        assert_eq!(profile.name, "Phòng Tin học 2");
        let legacy_text = std::fs::read_to_string(&legacy).unwrap();
        assert!(
            legacy_text.contains("room_name=Phòng Tin học 2"),
            "{legacy_text}"
        );
        let reloaded =
            RoomStore::load_or_migrate(rooms.clone(), Some(legacy.clone()), None).unwrap();
        assert_eq!(reloaded.active().unwrap().name, "Phòng Tin học 2");

        // Rename without code is refused (key is bound to the name);
        // rename with the code re-derives and flags the active change.
        assert!(store.edit(&created.id, "Phòng Tin học 2B", None).is_err());
        let (summary, active_changed) = store
            .edit(&created.id, "Phòng Tin học 2B", Some("phongtin2-2026"))
            .unwrap();
        assert!(summary.active && active_changed);
        assert_eq!(
            store.active().unwrap().derived_key,
            derive_room_key("Phòng Tin học 2B", "phongtin2-2026")
        );

        // Editing a non-active room does not flag a server switch.
        let first_id = store.summaries()[0].id.clone();
        let (_, changed) = store
            .edit(&first_id, "Phòng Tin học 1", Some("phongtin1-2026"))
            .unwrap();
        assert!(!changed);

        // Deleting the active room falls back to the remaining one;
        // deleting the last room is refused.
        let fallback = store.delete(&created.id).unwrap().unwrap();
        assert_eq!(fallback.name, "Phòng Tin học 1");
        assert_eq!(store.active().unwrap().name, "Phòng Tin học 1");
        assert!(store.delete(&fallback.id).is_err());
        assert!(store.delete("khong-ton-tai").is_err());
        assert!(store.select("khong-ton-tai").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_rooms_file_is_reported_not_overwritten() {
        let dir = temp_dir("corrupt");
        let rooms = dir.join(ROOMS_FILE_NAME);
        std::fs::write(&rooms, "[room]\nid=abc\nname=Phòng Tin học 1\n").unwrap();
        let err = RoomStore::load_or_migrate(
            rooms.clone(),
            None,
            Some(("Phòng Tin học 1".into(), KEY1.into())),
        )
        .unwrap_err();
        assert!(err.contains("bị hỏng"), "{err}");
        // Untouched, so the teacher/support can repair it by hand.
        assert_eq!(
            std::fs::read_to_string(&rooms).unwrap(),
            "[room]\nid=abc\nname=Phòng Tin học 1\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_with_equals_and_backslash_roundtrip() {
        let dir = temp_dir("escape");
        let rooms = dir.join(ROOMS_FILE_NAME);
        let mut store = RoomStore::load_or_migrate(rooms.clone(), None, None).unwrap();
        assert!(store.is_empty());
        let created = store
            .create_with_key("Phòng = Tin \\ học".into(), KEY1.into())
            .unwrap();
        assert!(created.active, "first profile becomes active");
        let reloaded = RoomStore::load_or_migrate(rooms, None, None).unwrap();
        assert_eq!(reloaded.active().unwrap().name, "Phòng = Tin \\ học");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
