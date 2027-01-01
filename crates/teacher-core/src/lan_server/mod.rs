//! Thread-safe multi-client LAN TCP Server & UDP Auto-Discovery Beacon for QLPM-AI v1.1.
//!
//! Handles concurrent Student Agent connections, challenge-response handshake with encrypted session, live heartbeats,
//! screen thumbnail caching, safe homework file collection with path-traversal protection,
//! action acknowledgments, and automatic SafeGuard CSV violation logging.

use crate::paths_settings::{
    collect_root, load_paths_settings, save_paths_settings, validate_dir_value, PathsSettings,
};
use crate::records::{
    ack_activity, is_windows_reserved_name, period_for_time, ActivityEntry, AttendanceEntry,
    ClassLogEntry, LocalDateTime, RecordsStore,
};
use crate::violation_log;
use qlpm_common::crypto::{ct_eq, hex_decode, hex_encode, random_bytes, sha256};
use qlpm_common::discovery::{
    broadcast_targets, encode_room_announcement_with_teacher, is_discovery_probe, TeacherBeacon,
};
use qlpm_common::protocol::{
    clean_display_text, sanitize_limited_text, validate_machine_id, write_frame,
    SafetyViolationEvent, ViolationCategory, MAX_COLLECT_BYTES, MAX_FRAME_BYTES,
};
use qlpm_common::wire::{
    agent_proof, hello_agent_version, hello_capabilities, hello_device_token, teacher_proof,
    AgentPacket, SecureSession, TeacherPacket, AEAD_TAG_BYTES, AGENT_CAP_DELETE_COLLECTED_CHECKS,
    STUDENT_EVENT_CLEAR, STUDENT_EVENT_DONE, STUDENT_EVENT_MESSAGE, STUDENT_EVENT_NEED_HELP,
    STUDENT_EVENT_RAISE_HAND,
};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_GLOBAL_ACKS: usize = 1_000;
const MAX_CONNECTIONS: usize = 128;
/// Hạn chờ lấy từ nguồn chung `qlpm_common::timeouts` để máy giáo
/// viên, máy trạm và bộ cài cùng một phân tầng (bắt tay tổng 30
/// giây, ghi 10 giây, phiên im lặng 30 giây).
const HANDSHAKE_TIMEOUT: Duration = qlpm_common::timeouts::HANDSHAKE_TIMEOUT;
const HEARTBEAT_DEADLINE: Duration = qlpm_common::timeouts::SESSION_IDLE_TIMEOUT;
const WRITE_TIMEOUT: Duration = qlpm_common::timeouts::SOCKET_WRITE_TIMEOUT;
const MAX_RECENT_VIOLATIONS: usize = 200;
const MAX_LAYOUT_JSON_BYTES: usize = 512 * 1024;
/// Trần số tệp một phiên thu (khớp giới hạn gói xóa pha 2): chặn máy
/// học sinh gửi vô hạn tệp rỗng làm đầy thư mục thu dù tổng dung lượng
/// chưa chạm trần 500 MB.
const MAX_COLLECT_FILES_PER_SESSION: usize = 10_000;
/// Phiên thu chỉ "đang chờ" trong 1 giờ kể từ lệnh thu của giáo viên;
/// FileCollected tới sau đó (hoặc không có lệnh thu nào) bị từ chối.
const MAX_COLLECT_SESSION_AGE: Duration = Duration::from_secs(60 * 60);

mod activity;
mod broadcast;
mod collect;
mod device_registry;
mod discovery;
mod dispatch;
mod pairing;
mod persistence;
mod session;
mod state;
#[cfg(test)]
mod tests;
mod update;

pub use self::broadcast::{BroadcastProfile, BroadcastSource, BroadcastStatusSnapshot};
pub use self::collect::{sanitize_basename, sanitize_machine_dir};
pub use self::dispatch::{
    DispatchError, DispatchReport, ExamBlockerInfo, LockStatusSummary, UnlockTemporaryReport,
};
pub use self::pairing::{PairingCodeInfo, SetTeacherPasswordOutcome, TeacherPasswordStatus};
pub use self::persistence::validate_machine_number;
pub use self::state::{ConnectedStationSnapshot, ConnectionEvent};
pub use self::update::UpdateStatusSnapshot;

use self::activity::*;
use self::broadcast::*;
use self::collect::*;
use self::device_registry::{DeviceRegistry, JoinRateLimiter};
use self::discovery::*;
use self::dispatch::*;
use self::pairing::{handle_pairing_claim, TeacherPasswordState};
use self::persistence::*;
use self::session::*;
use self::state::*;

pub struct TeacherServer;

#[derive(Clone)]
pub struct TeacherServerHandle {
    shared: Arc<ServerShared>,
}

impl TeacherServer {
    /// Start the Teacher LAN TCP server (and optional UDP auto-discovery beacon when `udp_port > 0`).
    pub fn start(
        bind_ip: &str,
        tcp_port: u16,
        udp_port: u16,
        room_secret: String,
        data_dir: PathBuf,
    ) -> Result<TeacherServerHandle, String> {
        Self::start_with_room_name(
            bind_ip,
            tcp_port,
            udp_port,
            room_secret,
            "Phòng Tin học".to_string(),
            data_dir,
        )
    }

    pub fn start_with_room_name(
        bind_ip: &str,
        tcp_port: u16,
        udp_port: u16,
        room_secret: String,
        room_name: String,
        data_dir: PathBuf,
    ) -> Result<TeacherServerHandle, String> {
        if room_secret.chars().count() < 24 || room_secret.eq_ignore_ascii_case("phongmay") {
            return Err(
                "room_secret không hợp lệ: cần ít nhất 24 ký tự và không được dùng giá trị mặc định cũ."
                    .to_string(),
            );
        }
        let bind_addr = format!("{bind_ip}:{tcp_port}");
        let listener = TcpListener::bind(&bind_addr)
            .map_err(|e| format!("Không mở được cổng TCP '{bind_addr}': {e}"))?;
        let bound_tcp_port = listener
            .local_addr()
            .map_err(|e| format!("Không đọc được địa chỉ TCP cục bộ: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Không đặt được nonblocking cho TCP listener: {e}"))?;

        let machine_numbers = load_machine_numbers(&data_dir);
        // Khóa ký cập nhật: sinh một lần vào data_dir rồi dùng mãi.
        // File hỏng/không ghi được thì dừng khởi động với hướng dẫn rõ
        // (khôi phục bản sao lưu server_data, hoặc xóa file để sinh khóa
        // mới rồi cài thủ công ghim lại từng máy) thay vì lặng lẽ đổi
        // khóa làm mọi máy đã ghim từ chối cập nhật không rõ lý do.
        let update_signing_key = update::load_or_create_update_signing_key(&data_dir)?;
        let shared = Arc::new(ServerShared {
            bound_tcp_port,
            active_room: RwLock::new(ActiveRoom {
                name: if room_name.trim().is_empty() {
                    "Phòng Tin học".to_string()
                } else {
                    room_name.trim().to_string()
                },
                derived_key: room_secret,
                generation: 1,
            }),
            active_connections: AtomicUsize::new(0),
            data_dir: data_dir.clone(),
            shutdown: AtomicBool::new(false),
            next_conn_id: AtomicU64::new(1),
            stations: Mutex::new(BTreeMap::new()),
            global_acks: Mutex::new(Vec::new()),
            recent_violations: Mutex::new(Vec::new()),
            connection_events: Mutex::new(VecDeque::new()),
            probe_seen: Mutex::new(BTreeMap::new()),
            log_mutex: Mutex::new(()),
            layout_mutex: Mutex::new(()),
            latest_collected_dir: Mutex::new(None),
            machine_numbers: Mutex::new(machine_numbers),
            machine_numbers_seq: AtomicU64::new(0),
            machine_numbers_persisted_seq: Mutex::new(0),
            violation_dedupe: Mutex::new(BTreeMap::new()),
            records: RecordsStore::new(data_dir.clone()),
            records_mutex: Mutex::new(()),
            paths_settings: Mutex::new(load_paths_settings(&data_dir)),
            folder_ack_info: Mutex::new(BTreeMap::new()),
            broadcast: Arc::new(BroadcastController::new()),
            room_schedule: crate::room_schedule::RoomScheduleStore::new(&data_dir),
            room_schedule_mutex: Mutex::new(()),
            teacher_password: Mutex::new(TeacherPasswordState::load(&data_dir)),
            device_registry: Mutex::new(DeviceRegistry::load(&data_dir)),
            join_rate_limiter: Mutex::new(JoinRateLimiter::default()),
            update_job: Mutex::new(None),
            update_signing_key,
            exam: Arc::new(crate::exam::ExamManager::new(data_dir.clone())),
            exam_lock_leases: Mutex::new(BTreeMap::new()),
            exam_lock_leases_loaded: AtomicBool::new(false),
            room_change_mutex: Mutex::new(()),
            station_lock_states: Mutex::new(BTreeMap::new()),
            station_lock_states_loaded: AtomicBool::new(false),
        });

        // Ca thi khôi phục từ file cũ chưa có phòng: gán phòng hiện
        // tại ngay lúc khởi động (rỗng = phòng hiện tại khi khôi phục)
        // để ca gắn cố định với phòng này, không trôi theo lần chuyển
        // phòng sau. Lease cũ thiếu phòng cũng nạp ngay tại đây để
        // được gán phòng hiện tại, trước mọi lần chuyển phòng.
        shared
            .exam
            .bind_legacy_session_room(&active_room_snapshot(&shared).name);
        ensure_exam_lock_leases_loaded(&shared);
        update::load_persisted_queue(&shared);
        // Optional UDP discovery: periodic signed beacon broadcast plus a
        // probe responder that answers student discovery probes unicast.
        if udp_port > 0 {
            let beacon_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("qlpm-udp-beacon".to_string())
                .spawn(move || run_udp_beacon(beacon_shared, udp_port))
                .map_err(|e| format!("Không khởi chạy được luồng UDP beacon: {e}"))?;
            let probe_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("qlpm-udp-probe".to_string())
                .spawn(move || run_udp_probe_responder(probe_shared, udp_port))
                .map_err(|e| format!("Không khởi chạy được luồng trả lời dò máy giáo viên: {e}"))?;
        }

        // TCP accept loop
        let accept_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("qlpm-tcp-accept".to_string())
            .spawn(move || run_accept_loop(listener, accept_shared))
            .map_err(|e| format!("Không khởi chạy được luồng chấp nhận TCP: {e}"))?;

        // Luồng nền thu bài hết giờ: độc lập panel Kiểm tra, đóng
        // panel/tắt poll trạng thái vẫn phát lệnh thu đúng giờ.
        {
            let watchdog_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("qlpm-exam-expire".to_string())
                .spawn(move || run_exam_expire_watchdog(watchdog_shared))
                .map_err(|e| format!("Không khởi chạy được luồng thu bài hết giờ: {e}"))?;
        }

        Ok(TeacherServerHandle { shared })
    }
}

impl TeacherServerHandle {
    pub fn exam_manager(&self) -> Arc<crate::exam::ExamManager> {
        Arc::clone(&self.shared.exam)
    }

    pub fn room_name(&self) -> String {
        self.shared
            .active_room
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .name
            .clone()
    }

    pub fn bound_tcp_port(&self) -> u16 {
        self.shared.bound_tcp_port
    }

    /// Phòng của ca kiểm tra chưa kết thúc, nếu có (chuỗi rỗng là ca
    /// cũ chưa gán phòng, coi như phòng hiện tại).
    pub fn unfinished_exam_room(&self) -> Option<String> {
        if self.shared.exam.has_unfinished_session() {
            self.shared.exam.session_room_name()
        } else {
            None
        }
    }

    /// Chặn đổi phòng đang phục vụ khi còn ca kiểm tra chưa kết thúc.
    /// `target_room_name` là phòng sắp chuyển tới: chuyển *về* đúng
    /// phòng của ca (khi máy giáo viên đang ở phòng khác, ví dụ khôi
    /// phục ca sau khởi động lại) vẫn được phép để thầy thu/kết thúc
    /// ca; chuyển đi nơi khác bị chặn để máy trùng mã ở phòng mới
    /// không nhận nhầm đề/khóa/lease của ca đang chạy. Đường HTTP
    /// quản lí phòng gọi hàm này trước khi sửa hồ sơ phòng để hồ sơ
    /// không lệch với phòng máy chủ đang phục vụ khi bị chặn.
    pub fn ensure_room_switch_allowed(&self, target_room_name: &str) -> Result<(), String> {
        let Some(session_room) = self.unfinished_exam_room() else {
            return Ok(());
        };
        let current = self.room_name();
        if !session_room.is_empty()
            && target_room_name.trim() == session_room
            && current != session_room
        {
            return Ok(());
        }
        let where_room = if session_room.is_empty() {
            format!("phòng '{current}'")
        } else {
            format!("phòng '{session_room}'")
        };
        Err(format!(
            "Chưa chuyển phòng được: đang có ca kiểm tra chưa kết thúc ở {where_room}. Thầy kết thúc ca kiểm tra (thu bài xong) rồi mới chuyển phòng, để máy trùng mã ở phòng khác không nhận nhầm đề/khóa của ca này."
        ))
    }

    /// Switch the served room without restarting: beacon/announcement/
    /// auth immediately use the new room, and every station of the old
    /// room is disconnected safely (sockets shut down, grid cleared) so
    /// only matching name+code students of the new room can connect and
    /// show. Returns how many old-room stations were disconnected.
    /// The derived key is never returned anywhere.
    /// Khóa tuần tự hóa chuyển phòng/phát đề (xem `room_change_mutex`).
    /// Đường phát đề giữ khóa này quanh bước tạo ca gắn phòng hiện tại.
    pub fn lock_room_change(&self) -> std::sync::MutexGuard<'_, ()> {
        self.shared
            .room_change_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn switch_room(&self, room_name: &str, derived_key: &str) -> Result<usize, String> {
        let _room_change = self.lock_room_change();
        let name = room_name.trim();
        if name.is_empty() {
            return Err("Tên phòng không được để trống.".to_string());
        }
        if derived_key.chars().count() < 24 || derived_key.eq_ignore_ascii_case("phongmay") {
            return Err(
                "Khóa phòng không hợp lệ: cần ít nhất 24 ký tự và không dùng giá trị mặc định cũ."
                    .to_string(),
            );
        }
        // Đang có ca kiểm tra chưa kết thúc thì không chuyển phòng
        // (trừ chuyển về đúng phòng của ca để thu/kết thúc ca). Chọn
        // lại đúng phòng + khóa hiện tại là không đổi gì nên vẫn qua.
        {
            let room = active_room_snapshot(&self.shared);
            if !(room.name == name && room.derived_key == derived_key) {
                self.ensure_room_switch_allowed(name)?;
            }
        }
        let (old_name, generation) = {
            let mut room = self
                .shared
                .active_room
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if room.name == name && room.derived_key == derived_key {
                return Ok(0); // already serving this exact room
            }
            let old_name = room.name.clone();
            room.name = name.to_string();
            room.derived_key = derived_key.to_string();
            room.generation = room.generation.wrapping_add(1);
            (old_name, room.generation)
        };
        // Rút máy thế hệ cũ ngay sau khi đổi phòng, trước mọi I/O đĩa:
        // luồng đọc của máy cũ thấy generation mới có thể tự rút khỏi
        // danh sách, làm số máy ngắt báo về 0 dù đã ngắt thật.
        let writers: Vec<Arc<Mutex<StationWriter>>> = {
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let old: Vec<_> = guard
                .values()
                .filter(|st| st.room_generation != generation)
                .map(|st| Arc::clone(&st.writer))
                .collect();
            guard.retain(|_, st| st.room_generation == generation);
            old
        };
        self.shared
            .teacher_password
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pairing_clear();
        let _ = stop_broadcast_internal(&self.shared, 0);
        update::cancel_job_on_room_switch(&self.shared);
        let disconnected = writers.len();
        for writer in writers {
            if let Ok(guard) = writer.lock() {
                let _ = guard.stream.shutdown(Shutdown::Both);
            }
        }
        // Trạng thái tạm của phòng cũ không được lẫn sang phòng mới:
        // nhật ký ack/vi phạm hiển thị, thư mục bài thu gần nhất, khóa
        // chống trùng vi phạm và thông tin ack gửi thư mục đều thuộc
        // phòng cũ. (Sơ đồ phòng lưu riêng từng phòng, xem layout.)
        self.shared
            .global_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.shared
            .recent_violations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        *self
            .shared
            .latest_collected_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        self.shared
            .violation_dedupe
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.shared
            .folder_ack_info
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.shared.exam.clear_probes();
        record_connection_event_kind(
            &self.shared,
            "",
            "",
            "room-switch",
            &format!(
                "Đã chuyển phòng từ '{old_name}' sang '{name}' (không cần khởi động lại); đã ngắt {disconnected} máy của phòng cũ. Máy học sinh của phòng mới sẽ tự dò và kết nối."
            ),
        );
        Ok(disconnected)
    }

    /// Xóa một máy khỏi phòng: thu hồi khóa thiết bị bền vững, ngắt kết
    /// nối hiện tại. Khóa cũ không vào lại được; cài lại (khóa mới) +
    /// đúng mã phòng 4 ký tự mới vào lại. Máy cũ chưa có khóa thiết bị
    /// chỉ ngắt kết nối được, cần cập nhật/cài lại để thu hồi thật.
    pub fn revoke_station(&self, machine_id: &str) -> Result<bool, String> {
        let room = active_room_snapshot(&self.shared);
        let (token_hash, writer) = {
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match guard.remove(machine_id) {
                Some(st) => (st.device_token_hash.clone(), Some(Arc::clone(&st.writer))),
                None => (String::new(), None),
            }
        };
        // Máy đang offline: tìm khóa đã đăng ký theo machine_id.
        let token_hash = if token_hash.is_empty() {
            let reg = self
                .shared
                .device_registry
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            reg.records
                .iter()
                .find(|r| r.room_name == room.name && r.machine_id == machine_id && !r.revoked)
                .map(|r| r.token_hash.clone())
                .unwrap_or_default()
        } else {
            token_hash
        };
        if token_hash.is_empty() && writer.is_none() {
            return Err("Không tìm thấy máy này trong phòng hiện tại (máy cũ chưa có khóa thiết bị thì cập nhật/cài lại rồi xóa).".to_string());
        }
        let revoked = self
            .shared
            .device_registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revoke(&self.shared.data_dir, &room.name, &token_hash, machine_id);
        if let Some(writer) = writer {
            if let Ok(guard) = writer.lock() {
                let _ = guard.stream.shutdown(Shutdown::Both);
            }
        }
        // Máy cài lại là agent mới với khóa mặc định: quên trạng thái
        // khóa của bản cài cũ, không gieo lại khi máy vào phòng.
        forget_station_lock_state(&self.shared, &room.name, machine_id);
        record_connection_event_kind(&self.shared, "", machine_id, "revoked",
            "Giáo viên đã xóa máy khỏi phòng và thu hồi khóa thiết bị; máy muốn vào lại phải cài lại bằng mã phòng.");
        Ok(revoked)
    }

    pub fn connected_stations(&self) -> Vec<ConnectedStationSnapshot> {
        // Lọc theo generation phòng đang phục vụ ở mọi đường đọc:
        // chuyển phòng đổi generation trước khi dọn stations, nên
        // trong khoảng đua đó snapshot (kể cả collected_dir của máy)
        // của phòng cũ không được hiện sang phòng mới.
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self
            .shared
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|st| st.ready && st.room_generation == generation)
            .map(StationState::snapshot)
            .collect()
    }

    pub fn station_snapshot(&self, machine_id: &str) -> Option<ConnectedStationSnapshot> {
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self
            .shared
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.ready && st.room_generation == generation)
            .map(StationState::snapshot)
    }

    pub fn latest_thumb_shared(&self, machine_id: &str) -> Option<Arc<(String, Vec<u8>)>> {
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self
            .shared
            .stations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.room_generation == generation)
            .and_then(|st| st.latest_thumb.as_ref().map(Arc::clone))
    }

    pub fn latest_thumb(&self, machine_id: &str) -> Option<Vec<u8>> {
        self.latest_thumb_shared(machine_id)
            .map(|entry| entry.1.clone())
    }

    pub fn latest_thumb_with_format(&self, machine_id: &str) -> Option<(String, Vec<u8>)> {
        self.latest_thumb_shared(machine_id)
            .map(|entry| (entry.0.clone(), entry.1.clone()))
    }

    pub fn recent_acks(&self) -> Vec<(String, u64, bool, String)> {
        // Chỉ ack của generation phòng đang phục vụ: gói phòng cũ ghi
        // dở xong sau lúc chuyển phòng không lọt vào `/api/acks` của
        // phòng mới (dù `switch_room` đã xóa danh sách, gói ghi sau
        // thời điểm xóa vẫn phải bị lọc ở đường đọc này).
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self
            .shared
            .global_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .filter(|(gen, ..)| *gen == generation)
            .map(|(_, machine_id, request_id, ok, summary)| {
                (machine_id.clone(), *request_id, *ok, summary.clone())
            })
            .collect()
    }

    pub fn connection_events(&self) -> Vec<ConnectionEvent> {
        let guard = self
            .shared
            .connection_events
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }

    pub fn recent_violations(&self) -> Vec<SafetyViolationEvent> {
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self
            .shared
            .recent_violations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .filter(|(gen, _)| *gen == generation)
            .map(|(_, event)| event.clone())
            .collect()
    }

    /// Attendance rows saved for one date, from
    /// `data_dir/DiemDanh/<phòng>/<date>.tsv`. `room` restricts the
    /// view to that room; `None` returns every room. The HTTP layer
    /// defaults an absent `room` parameter to the current room, so
    /// callers here must choose the scope explicitly.
    pub fn attendance_entries(
        &self,
        date: &str,
        room: Option<&str>,
    ) -> Result<Vec<AttendanceEntry>, String> {
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.records.list_attendance_for_room(date, room)
    }

    pub fn attendance_csv(&self, date: &str, room: Option<&str>) -> Result<Vec<u8>, String> {
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.records.attendance_csv_for_room(date, room)
    }

    /// Activity-log rows saved for one date, from
    /// `data_dir/NhatKyHoatDong/<phòng>/<date>.tsv`; same room scope
    /// rule as `attendance_entries`.
    pub fn activity_entries(
        &self,
        date: &str,
        room: Option<&str>,
    ) -> Result<Vec<ActivityEntry>, String> {
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.records.list_activity_for_room(date, room)
    }

    pub fn activity_csv(&self, date: &str, room: Option<&str>) -> Result<Vec<u8>, String> {
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.records.activity_csv_for_room(date, room)
    }

    /// Today's classroom log for the active room (local date), merged
    /// from server activity rows + UI-posted lines, so a page reload /
    /// app-window reopen shows the whole lesson so far. See
    /// `records::RecordsStore::class_log_entries`.
    pub fn class_log_entries(&self) -> Result<Vec<ClassLogEntry>, String> {
        let now = LocalDateTime::now_local();
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared
            .records
            .class_log_entries(&self.room_name(), &now.date)
    }

    /// Append one UI-posted classroom-log line for the active room.
    /// `Ok(None)` = routine screenshot/stream noise, filtered like the
    /// activity log. The derived room key is redacted if it ever
    /// appears in the text; the room code itself is never stored here.
    pub fn append_class_log(
        &self,
        kind: &str,
        text: &str,
    ) -> Result<Option<ClassLogEntry>, String> {
        let derived_key = active_room_snapshot(&self.shared).derived_key;
        let text = if derived_key.len() >= 24 && text.contains(&derived_key) {
            text.replace(&derived_key, "***")
        } else {
            text.to_string()
        };
        let now = LocalDateTime::now_local();
        let _guard = self
            .shared
            .records_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared
            .records
            .append_class_log(&self.room_name(), kind, &text, &now)
    }

    /// Lịch phòng máy (Mốc 3): chuỗi lặp theo học kỳ, lọc theo phòng.
    pub fn room_schedule_list(
        &self,
        room_id: Option<&str>,
        room_name: Option<&str>,
    ) -> Result<Vec<crate::room_schedule::ScheduleEntry>, String> {
        let _guard = self
            .shared
            .room_schedule_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.room_schedule.list(room_id, room_name)
    }

    pub fn room_schedule_week(
        &self,
        room_id: Option<&str>,
        room_name: Option<&str>,
        week_start: &str,
    ) -> Result<Vec<crate::room_schedule::ScheduleOccurrence>, String> {
        let _guard = self
            .shared
            .room_schedule_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared
            .room_schedule
            .occurrences_in_week(room_id, room_name, week_start)
    }

    pub fn room_schedule_create(
        &self,
        entry: crate::room_schedule::ScheduleEntry,
    ) -> Result<crate::room_schedule::ScheduleEntry, String> {
        let _guard = self
            .shared
            .room_schedule_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.room_schedule.create(entry)
    }

    pub fn room_schedule_delete_occurrence(
        &self,
        id: &str,
        date: &str,
    ) -> Result<crate::room_schedule::ScheduleEntry, String> {
        let _guard = self
            .shared
            .room_schedule_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.room_schedule.delete_occurrence(id, date)
    }

    pub fn room_schedule_delete_series(
        &self,
        id: &str,
    ) -> Result<crate::room_schedule::ScheduleEntry, String> {
        let _guard = self
            .shared
            .room_schedule_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.shared.room_schedule.delete_series(id)
    }

    /// Teacher correction of a mistyped attendance name/class. When the
    /// row is today's, in the active room, in the *current* period and
    /// that station is online, its displayed `student_name` updates
    /// immediately too. Sửa một dòng của tiết cũ trong ngày không được
    /// ghi đè tên đang hiện của tiết hiện tại. The edit itself is
    /// written to the activity log.
    pub fn update_attendance(
        &self,
        id: &str,
        student_name: Option<&str>,
        class_name: Option<&str>,
    ) -> Result<AttendanceEntry, String> {
        let now = LocalDateTime::now_local();
        let entry = {
            let _guard = self
                .shared
                .records_mutex
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.shared
                .records
                .update_attendance(id, student_name, class_name, &now)?
        };
        let active_room = active_room_snapshot(&self.shared);
        if attendance_edit_updates_display(&entry, &now, &active_room.name) {
            let display_name = if entry.class_name.is_empty() {
                entry.student_name.clone()
            } else {
                format!("{} ({})", entry.student_name, entry.class_name)
            };
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(st) = guard.get_mut(&entry.machine_id) {
                if st.ready && st.room_generation == active_room.generation {
                    st.student_name = display_name;
                }
            }
        }
        log_activity(
            &self.shared,
            &entry.room,
            &entry.machine_id,
            &entry.machine_number,
            &entry.student_name,
            "attendance-updated",
            format!(
                "Giáo viên sửa điểm danh ngày {}: {} ({})",
                entry.date, entry.student_name, entry.class_name
            ),
        );
        Ok(entry)
    }

    /// Record a Wake-on-LAN send in the activity log (the machines are
    /// offline by definition, so the row carries the MAC list instead of
    /// a machine id / student name).
    pub fn log_teacher_wol(&self, macs: &[String], sent: usize) {
        if sent == 0 || macs.is_empty() {
            return;
        }
        log_activity(
            &self.shared,
            &self.room_name(),
            "",
            "",
            "",
            "wol",
            format!(
                "Giáo viên bật máy qua mạng (Wake-on-LAN): {} (đã gửi {sent} gói)",
                macs.join(", ")
            ),
        );
    }

    /// Sơ đồ phòng của phòng đang phục vụ (`layouts/<phòng>-<hash>.json`
    /// trong thư mục dữ liệu): mỗi phòng một tệp riêng, chuyển phòng
    /// không còn mang sơ đồ dãy/máy của phòng cũ sang phòng mới. Tệp
    /// chung cũ `room_layout.json` (bản trước) được phòng đầu tiên mở
    /// sau khi nâng cấp nhận về (di chuyển thành tệp của phòng đó) để
    /// các phòng khác không nhận nhầm cùng một sơ đồ.

    pub fn broadcast_status(&self) -> BroadcastStatusSnapshot {
        broadcast_status_snapshot(&self.shared)
    }

    pub fn start_broadcast(
        &self,
        req_id: u64,
        source: BroadcastSource,
        mode: u8,
        fps: u8,
        profile: BroadcastProfile,
        targets: Option<&[String]>,
        audio: bool,
        label: Option<&str>,
    ) -> Result<BroadcastStatusSnapshot, String> {
        self.start_broadcast_report(req_id, source, mode, fps, profile, targets, audio, label)
            .map_err(|err| err.message)
    }

    /// Như `start_broadcast`, lỗi do ca kiểm tra kèm `exam_blocker`.
    #[allow(clippy::too_many_arguments)]
    pub fn start_broadcast_report(
        &self,
        req_id: u64,
        source: BroadcastSource,
        mode: u8,
        fps: u8,
        profile: BroadcastProfile,
        targets: Option<&[String]>,
        audio: bool,
        label: Option<&str>,
    ) -> Result<BroadcastStatusSnapshot, DispatchError> {
        start_broadcast_internal(
            &self.shared,
            req_id,
            source,
            mode,
            fps,
            profile,
            targets,
            audio,
            label,
        )
    }

    pub fn stop_broadcast(&self, req_id: u64) -> BroadcastStatusSnapshot {
        stop_broadcast_internal(&self.shared, req_id)
    }

    pub fn shutdown(&self) {
        let _ = stop_broadcast_internal(&self.shared, 0);
        self.shared.shutdown.store(true, Ordering::SeqCst);
        let writers: Vec<Arc<Mutex<StationWriter>>> = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.values().map(|st| Arc::clone(&st.writer)).collect()
        };
        for writer in writers {
            if let Ok(guard) = writer.lock() {
                let _ = guard.stream.shutdown(Shutdown::Both);
            }
        }
    }
}
