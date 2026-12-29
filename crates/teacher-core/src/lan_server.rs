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
use qlpm_common::discovery::{broadcast_targets, encode_room_announcement, is_discovery_probe, TeacherBeacon};
use qlpm_common::protocol::{
    clean_display_text, sanitize_limited_text, validate_machine_id, write_frame,
    SafetyViolationEvent, ViolationCategory, MAX_COLLECT_BYTES, MAX_FRAME_BYTES,
};
use qlpm_common::wire::{
    agent_proof, hello_capabilities, teacher_proof, AgentPacket, SecureSession, TeacherPacket,
    AEAD_TAG_BYTES, AGENT_CAP_DELETE_COLLECTED_CHECKS, STUDENT_EVENT_CLEAR, STUDENT_EVENT_DONE,
    STUDENT_EVENT_MESSAGE, STUDENT_EVENT_NEED_HELP, STUDENT_EVENT_RAISE_HAND,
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
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_DEADLINE: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RECENT_VIOLATIONS: usize = 200;
const MAX_LAYOUT_JSON_BYTES: usize = 512 * 1024;
/// Trần số tệp một phiên thu (khớp giới hạn gói xóa pha 2): chặn máy
/// học sinh gửi vô hạn tệp rỗng làm đầy thư mục thu dù tổng dung lượng
/// chưa chạm trần 500 MB.
const MAX_COLLECT_FILES_PER_SESSION: usize = 10_000;
/// Phiên thu chỉ "đang chờ" trong 1 giờ kể từ lệnh thu của giáo viên;
/// FileCollected tới sau đó (hoặc không có lệnh thu nào) bị từ chối.
const MAX_COLLECT_SESSION_AGE: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedStationSnapshot {
    pub machine_id: String,
    pub hostname: String,
    pub student_name: String,
    /// Windows user name of the student PC, captured at Hello (the agent
    /// sends USERNAME as the initial student_name). Kept separately so
    /// check-in overwriting student_name with "Họ tên (Lớp)" never loses
    /// the user name the teacher UI shows on the machine card.
    pub user_name: String,
    pub mac_address: String,
    pub peer_addr: String,
    pub active_app: String,
    pub window_title: String,
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub locked: bool,
    pub running_apps: Vec<String>,
    pub has_thumb: bool,
    pub thumb_size: usize,
    pub thumb_format: String,
    pub thumb_seq: u64,
    pub violations_count: usize,
    pub collected_files: Vec<String>,
    pub last_ack: Option<(u64, bool, String)>,
    /// Student bubble state (StudentEvent): raised hand / needs help / done.
    pub hand: bool,
    pub help: bool,
    pub done: bool,
    /// Latest free-text message from the student bubble ("" when none).
    pub student_message: String,
    /// UTC ISO timestamp of the latest StudentEvent ("" when none yet).
    pub student_event_at: String,
    /// True between RequestCheckIn and StudentCheckIn/cancel/disconnect.
    pub checkin_pending: bool,
    /// Directory of the most recent homework collection for this station
    /// (`data_dir/BaiDaThu/<room>/<date>/<HHmmss>_<machine_id>`), "" if none.
    pub collected_dir: String,
    /// Human summary of the most recent CollectFiles ack ("" if none).
    pub last_collect_summary: String,
    /// Teacher-assigned machine number shown on the student bubble
    /// (persisted per room+machine; "" when not assigned yet).
    pub machine_number: String,
    pub bubble_enabled: bool,
    pub bubble_locked: bool,
    /// Student chat box open? Default off; hand-raise works regardless.
    pub chat_enabled: bool,
    /// Per-rule SafeGuard toggles last sent to this station.
    pub internet_lock: bool,
    pub app_lock: bool,
    pub sensitive_keywords: bool,
    pub coccoc_lock: bool,
    /// Trạng thái khóa USB lưu trữ thật agent báo về (đã kiểm chứng
    /// registry phía học sinh), không phải trạng thái giao diện tự đoán.
    pub usb_locked: bool,
    /// Lý do khóa/mở USB chưa đạt hoặc cảnh báo USBSTOR ("" khi sạch).
    pub usb_lock_error: String,
}

/// One in-flight homework collection, grouped by (station, request_id) so
/// every FileCollected of the same request lands in a single directory.
#[derive(Debug, Clone)]
struct CollectedFileRecord {
    relative_path: String,
    saved_path: PathBuf,
    bytes: u64,
    /// SHA-256 (hex) của đúng dữ liệu đã nhận/lưu, gửi kèm gói xóa pha
    /// 2 (`checks`) để agent chỉ xóa tệp còn khớp nội dung đã thu.
    sha256_hex: String,
}

#[derive(Debug, Clone)]
struct CollectSession {
    dir: Option<PathBuf>,
    file_count: usize,
    /// Tổng dung lượng đã nhận + đã giữ chỗ cho tệp đang ghi; không bao
    /// giờ vượt `MAX_COLLECT_BYTES` (500 MB) cho một phiên thu.
    total_bytes: u64,
    created: Instant,
    /// Chế độ kiểm tra: thu + kiểm chứng xong mới xóa bài trên máy HS.
    exam: bool,
    source_dir: String,
    files: Vec<CollectedFileRecord>,
    /// Có tệp FileCollected nào lưu lỗi trên máy giáo viên không.
    save_error: bool,
}

impl CollectSession {
    fn new(exam: bool, source_dir: String) -> Self {
        Self {
            dir: None,
            file_count: 0,
            total_bytes: 0,
            created: Instant::now(),
            exam,
            source_dir,
            files: Vec::new(),
            save_error: false,
        }
    }
}

struct StationState {
    conn_id: u64,
    /// Cờ khả năng agent quảng bá trong Hello (0 = agent cũ). Quyết định
    /// teacher có gửi `checks` kèm gói xóa bài kiểm tra hay gửi gói dạng
    /// cũ mà agent cũ decode được.
    agent_capabilities: u32,
    /// Room generation this station authenticated under. A room switch
    /// bumps the generation and disconnects every older station.
    room_generation: u64,
    machine_id: String,
    hostname: String,
    student_name: String,
    user_name: String,
    mac_address: String,
    peer_addr: String,
    active_app: String,
    window_title: String,
    cpu_pct: u8,
    ram_pct: u8,
    locked: bool,
    running_apps: Vec<String>,
    latest_thumb: Option<(String, Vec<u8>)>,
    thumb_seq: u64,
    violations_count: usize,
    collected_files: Vec<String>,
    last_ack: Option<(u64, bool, String)>,
    hand: bool,
    help: bool,
    done: bool,
    student_message: String,
    student_event_at: String,
    checkin_pending: bool,
    collected_dir: String,
    last_collect_summary: String,
    machine_number: String,
    bubble_enabled: bool,
    bubble_locked: bool,
    chat_enabled: bool,
    internet_lock: bool,
    app_lock: bool,
    sensitive_keywords: bool,
    coccoc_lock: bool,
    usb_locked: bool,
    usb_lock_error: String,
    /// In-flight collections by request_id (dir created on first file).
    collect_sessions: BTreeMap<u64, CollectSession>,
    ready: bool,
    writer: Arc<Mutex<StationWriter>>,
}

/// Write half of a station connection: the socket plus its encrypted session
/// (used only for sealing teacher -> agent frames).
struct StationWriter {
    stream: TcpStream,
    session: SecureSession,
}

impl StationState {
    fn snapshot(&self) -> ConnectedStationSnapshot {
        let (thumb_format, thumb_size) = self
            .latest_thumb
            .as_ref()
            .map(|(fmt, bytes)| (fmt.clone(), bytes.len()))
            .unwrap_or_else(|| (String::new(), 0));
        ConnectedStationSnapshot {
            machine_id: self.machine_id.clone(),
            hostname: self.hostname.clone(),
            student_name: self.student_name.clone(),
            user_name: self.user_name.clone(),
            mac_address: self.mac_address.clone(),
            peer_addr: self.peer_addr.clone(),
            active_app: self.active_app.clone(),
            window_title: self.window_title.clone(),
            cpu_pct: self.cpu_pct,
            ram_pct: self.ram_pct,
            locked: self.locked,
            running_apps: self.running_apps.clone(),
            has_thumb: thumb_size > 0,
            thumb_size,
            thumb_format,
            thumb_seq: self.thumb_seq,
            violations_count: self.violations_count,
            collected_files: self.collected_files.clone(),
            last_ack: self.last_ack.clone(),
            hand: self.hand,
            help: self.help,
            done: self.done,
            student_message: self.student_message.clone(),
            student_event_at: self.student_event_at.clone(),
            checkin_pending: self.checkin_pending,
            collected_dir: self.collected_dir.clone(),
            last_collect_summary: self.last_collect_summary.clone(),
            machine_number: self.machine_number.clone(),
            bubble_enabled: self.bubble_enabled,
            bubble_locked: self.bubble_locked,
            chat_enabled: self.chat_enabled,
            internet_lock: self.internet_lock,
            app_lock: self.app_lock,
            sensitive_keywords: self.sensitive_keywords,
            coccoc_lock: self.coccoc_lock,
            usb_locked: self.usb_locked,
            usb_lock_error: self.usb_lock_error.clone(),
        }
    }
}

/// One connection attempt outcome, shown in the teacher UI log so a
/// rejected student machine is diagnosable instead of silently absent
/// (real-test feedback 26/12/2026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionEvent {
    pub id: u64,
    pub peer_addr: String,
    pub machine_id: String,
    pub accepted: bool,
    pub kind: String,
    pub reason: String,
}

/// The room the server currently serves. Switching rooms (teacher moves
/// between labs) swaps this atomically: beacon, room announcement and
/// handshake auth all read it, so only students of the newly selected
/// room (matching name + code) can discover/connect/show afterwards.
#[derive(Debug, Clone)]
struct ActiveRoom {
    name: String,
    derived_key: String,
    generation: u64,
}

struct ServerShared {
    bound_tcp_port: u16,
    active_room: RwLock<ActiveRoom>,
    active_connections: AtomicUsize,
    data_dir: PathBuf,
    shutdown: AtomicBool,
    next_conn_id: AtomicU64,
    stations: Mutex<BTreeMap<String, StationState>>,
    /// Nhật ký lớp học (`/api/acks`) gắn room generation của kết nối
    /// đã gửi gói: gói của phòng cũ ghi xong sau khi đã chuyển phòng
    /// (xử lý dở lúc chuyển) không được hiện trong phòng mới —
    /// `recent_acks` lọc theo generation đang phục vụ, giống
    /// `recent_violations`. `switch_room` vẫn xóa sạch như lớp chắn
    /// thứ hai.
    global_acks: Mutex<Vec<(u64, String, u64, bool, String)>>,
    /// Vi phạm gần đây gắn room generation của kết nối đã gửi: gói đang
    /// ghi dở lúc chuyển phòng không được hiện trong phòng mới.
    recent_violations: Mutex<Vec<(u64, SafetyViolationEvent)>>,
    connection_events: Mutex<VecDeque<ConnectionEvent>>,
    probe_seen: Mutex<BTreeMap<String, Instant>>,
    log_mutex: Mutex<()>,
    layout_mutex: Mutex<()>,
    /// Most recent collection directory across all stations (for the
    /// "open collected folder" API); survives station disconnects. Gắn
    /// room generation của phiên thu: tệp ghi xong sau khi đã chuyển
    /// phòng không ghi ngược thành thư mục gần nhất của phòng mới.
    latest_collected_dir: Mutex<Option<(u64, PathBuf)>>,
    /// Teacher-assigned machine numbers keyed by (room_name, machine_id),
    /// persisted to `data_dir/machine_numbers.tsv`.
    machine_numbers: Mutex<BTreeMap<(String, String), String>>,
    /// Thứ tự bản chụp số máy: mỗi lần cập nhật map lấy một số tăng
    /// dần trong khóa map, ghi tệp tạm ngoài mọi khóa (tra cứu số máy
    /// không bao giờ chờ I/O đĩa), rồi chỉ rename đè khi bản chụp
    /// còn mới hơn bản đã lưu — hai lần ghi song song không đảo thứ
    /// tự làm mất số máy mới. `machine_numbers_persisted_seq` chỉ giữ
    /// trong lúc so thứ tự + rename, không giữ khi ghi/đọc đĩa.
    machine_numbers_seq: AtomicU64,
    machine_numbers_persisted_seq: Mutex<u64>,
    /// Last logged violation per (machine, category, rule) for dedupe, so
    /// a repeated detection does not flood the violation log/CSV.
/// Giá trị gắn room generation để khóa chống trùng của phòng cũ
    /// không chặn cảnh báo đầu tiên của phòng mới.
    violation_dedupe: Mutex<BTreeMap<String, (u64, Instant)>>,
    /// Persistent attendance list + activity log under `data_dir`
    /// (`DiemDanh/`, `NhatKyHoatDong/`); `records_mutex` serializes all
    /// file access so concurrent stations/HTTP edits cannot interleave.
    records: RecordsStore,
    records_mutex: Mutex<()>,
    /// Thư mục gửi/thu bài giáo viên đã chọn (lưu bền vững trong data_dir).
    paths_settings: Mutex<PathsSettings>,
    /// Request ids of an in-flight folder send, so the per-file acks of
    /// intermediate files do not flood the classroom/activity logs: only
    /// failures and the final file's ack (the one that opens the sent
    /// folder) are logged, enriched with the folder name/total.
    folder_ack_info: Mutex<BTreeMap<u64, FolderAckInfo>>,
}

#[derive(Debug, Clone)]
struct FolderAckInfo {
    folder_name: String,
    total_files: usize,
    is_final: bool,
    created: Instant,
}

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
        Self::start_with_room_name(bind_ip, tcp_port, udp_port, room_secret, "Phòng Tin học".to_string(), data_dir)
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
        let shared = Arc::new(ServerShared {
            bound_tcp_port,
            active_room: RwLock::new(ActiveRoom {
                name: if room_name.trim().is_empty() { "Phòng Tin học".to_string() } else { room_name.trim().to_string() },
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
        });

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

        Ok(TeacherServerHandle { shared })
    }
}

impl TeacherServerHandle {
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

    /// Switch the served room without restarting: beacon/announcement/
    /// auth immediately use the new room, and every station of the old
    /// room is disconnected safely (sockets shut down, grid cleared) so
    /// only matching name+code students of the new room can connect and
    /// show. Returns how many old-room stations were disconnected.
    /// The derived key is never returned anywhere.
    pub fn switch_room(&self, room_name: &str, derived_key: &str) -> Result<usize, String> {
        let name = room_name.trim();
        if name.is_empty() {
            return Err("Tên phòng không được để trống.".to_string());
        }
        if derived_key.chars().count() < 24 || derived_key.eq_ignore_ascii_case("phongmay") {
            return Err("Khóa phòng không hợp lệ: cần ít nhất 24 ký tự và không dùng giá trị mặc định cũ.".to_string());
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
        // Disconnect old-room stations. The active room was swapped
        // first, so a reconnect attempt racing this switch already has
        // to authenticate against the new room.
        let writers: Vec<Arc<Mutex<StationWriter>>> = {
            let mut guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            let old: Vec<_> = guard
                .values()
                .filter(|st| st.room_generation != generation)
                .map(|st| Arc::clone(&st.writer))
                .collect();
            guard.retain(|_, st| st.room_generation == generation);
            old
        };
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

    pub fn connected_stations(&self) -> Vec<ConnectedStationSnapshot> {
        // Lọc theo generation phòng đang phục vụ ở mọi đường đọc:
        // chuyển phòng đổi generation trước khi dọn stations, nên
        // trong khoảng đua đó snapshot (kể cả collected_dir của máy)
        // của phòng cũ không được hiện sang phòng mới.
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|st| st.ready && st.room_generation == generation)
            .map(StationState::snapshot)
            .collect()
    }

    pub fn latest_thumb(&self, machine_id: &str) -> Option<Vec<u8>> {
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.room_generation == generation)
            .and_then(|st| st.latest_thumb.as_ref().map(|(_, b)| b.clone()))
    }

    pub fn latest_thumb_with_format(&self, machine_id: &str) -> Option<(String, Vec<u8>)> {
        let generation = active_room_snapshot(&self.shared).generation;
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.room_generation == generation)
            .and_then(|st| st.latest_thumb.clone())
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
        let guard = self.shared.connection_events.lock().unwrap_or_else(|e| e.into_inner());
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

    /// Attendance rows saved for one date (all rooms), from
    /// `data_dir/DiemDanh/<phòng>/<date>.tsv`.
    pub fn attendance_entries(&self, date: &str) -> Result<Vec<AttendanceEntry>, String> {
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.records.list_attendance(date)
    }

    pub fn attendance_csv(&self, date: &str) -> Result<Vec<u8>, String> {
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.records.attendance_csv(date)
    }

    /// Activity-log rows saved for one date (all rooms), from
    /// `data_dir/NhatKyHoatDong/<phòng>/<date>.tsv`.
    pub fn activity_entries(&self, date: &str) -> Result<Vec<ActivityEntry>, String> {
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.records.list_activity(date)
    }

    pub fn activity_csv(&self, date: &str) -> Result<Vec<u8>, String> {
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.records.activity_csv(date)
    }

    /// Today's classroom log for the active room (local date), merged
    /// from server activity rows + UI-posted lines, so a page reload /
    /// app-window reopen shows the whole lesson so far. See
    /// `records::RecordsStore::class_log_entries`.
    pub fn class_log_entries(&self) -> Result<Vec<ClassLogEntry>, String> {
        let now = LocalDateTime::now_local();
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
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
        let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.shared
            .records
            .append_class_log(&self.room_name(), kind, &text, &now)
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
            let _guard = self.shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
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
    pub fn load_layout_json(&self) -> Option<String> {
        // layout_mutex là khóa chuyên dụng cho tệp sơ đồ: giữ trong lúc
        // migrate/đọc để hai yêu cầu không tranh nhau đổi tên tệp cũ.
        // Tên phòng lấy trong khóa để không đọc sơ đồ phòng vừa rời.
        let _guard = self
            .shared
            .layout_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dest_path = layout_path(&self.shared.data_dir, &self.room_name());
        migrate_legacy_layout(&self.shared.data_dir, &dest_path);
        fs::read_to_string(dest_path).ok()
    }

    pub fn save_layout_json(&self, body: &str) -> Result<(), String> {
        if body.len() > MAX_LAYOUT_JSON_BYTES {
            return Err("Dữ liệu sơ đồ phòng máy vượt quá giới hạn 512 KB".to_string());
        }
        let trimmed = body.trim();
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            return Err("Định dạng sơ đồ JSON không hợp lệ".to_string());
        }
        let _guard = self
            .shared
            .layout_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dest_path = layout_path(&self.shared.data_dir, &self.room_name());
        // Nhận tệp sơ đồ chung cũ về phòng này trước khi ghi đè, để
        // phòng khác sau này không migrate nhầm sơ đồ của phòng này.
        migrate_legacy_layout(&self.shared.data_dir, &dest_path);
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Không tạo được thư mục sơ đồ phòng: {e}"))?;
        }
        let tmp_path = dest_path.with_extension("json.tmp");
        fs::write(&tmp_path, trimmed.as_bytes())
            .map_err(|e| format!("Không ghi được tệp tạm sơ đồ: {e}"))?;
        fs::rename(&tmp_path, &dest_path).map_err(|e| {
            format!(
                "Không lưu được sơ đồ phòng '{}': {e}",
                dest_path.display()
            )
        })?;
        Ok(())
    }

    pub fn send_to_station(&self, machine_id: &str, packet: &TeacherPacket) -> Result<(), String> {
        let (writer, agent_capabilities) = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .get(machine_id)
                .filter(|st| st.ready)
                .map(|st| (Arc::clone(&st.writer), st.agent_capabilities))
                .ok_or_else(|| format!("Máy trạm '{machine_id}' không đang kết nối"))?
        };
        let packet = &packet_for_agent_capabilities(packet, agent_capabilities);
        // Lệnh thu gửi trực tiếp: đăng ký phiên chờ TRƯỚC khi ghi
        // socket, nếu không máy học sinh trả tệp rất nhanh có thể tới
        // trước lúc đăng ký và bị từ chối oan như tệp không được yêu cầu.
        let newly_registered =
            register_collect_sessions(&self.shared, &[machine_id.to_string()], packet);
        if let Err(err) = write_teacher_packet(&writer, packet) {
            unregister_collect_sessions(&self.shared, &newly_registered, packet);
            return Err(err);
        }
        apply_sent_packet_side_effects(&self.shared, &[machine_id.to_string()], packet);
        log_teacher_command(&self.shared, &[machine_id.to_string()], packet);
        Ok(())
    }

    /// Thư mục gửi/thu bài giáo viên đã chọn (mặc định send rỗng,
    /// collect là `server_data/BaiDaThu`).
    pub fn paths_settings(&self) -> PathsSettings {
        self.shared
            .paths_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Cập nhật lựa chọn thư mục và lưu bền vững vào `server_data`.
    /// `None` = giữ nguyên; `send_dir=Some("")` xóa lựa chọn gửi;
    /// `collect_dir=Some("")` về mặc định `server_data/BaiDaThu`.
    /// Thư mục gửi phải tồn tại; thư mục thu được tạo ngay để kiểm chứng
    /// ghi được trước khi vào tiết kiểm tra.
    pub fn update_paths_settings(
        &self,
        send_dir: Option<String>,
        collect_dir: Option<String>,
    ) -> Result<PathsSettings, String> {
        let mut next = self.paths_settings();
        if let Some(raw) = send_dir {
            let value = validate_dir_value("Thư mục gửi bài", &raw)?;
            if !value.is_empty() && !PathBuf::from(&value).is_dir() {
                return Err(format!(
                    "Thư mục gửi bài không tồn tại hoặc không phải thư mục: '{value}'"
                ));
            }
            next.send_dir = value;
        }
        if let Some(raw) = collect_dir {
            let value = validate_dir_value("Thư mục thu bài", &raw)?;
            if value.is_empty() {
                next.collect_dir = PathsSettings::defaults(&self.shared.data_dir).collect_dir;
            } else {
                fs::create_dir_all(&value).map_err(|e| {
                    format!("Không tạo/mở được thư mục thu bài '{value}': {e}")
                })?;
                if !PathBuf::from(&value).is_dir() {
                    return Err(format!(
                        "Thư mục thu bài không phải thư mục: '{value}'"
                    ));
                }
                next.collect_dir = value;
            }
        }
        // Lưu file trước, thành công mới đổi trạng thái trong bộ nhớ.
        save_paths_settings(&self.shared.data_dir, &next)?;
        let mut guard = self
            .shared
            .paths_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
        Ok(next)
    }

    /// Gửi lệnh thu bài, đăng ký phiên thu kèm cờ chế độ kiểm tra trước
    /// khi gói tới máy học sinh. Pha xóa bài (nếu kiểm tra) chỉ chạy sau
    /// khi ack thu về và máy giáo viên kiểm chứng đủ tệp/dung lượng đã
    /// lưu — xem `exam_delete_decision`. Máy gửi lỗi bị gỡ phiên ngay để
    /// không còn phiên kiểm tra treo.
    pub fn send_collect(
        &self,
        machine_ids: Option<&[String]>,
        packet: &TeacherPacket,
        exam: bool,
    ) -> Result<usize, String> {
        let (request_id, source_dir) = match packet {
            TeacherPacket::CollectFiles {
                request_id,
                source_dir,
                ..
            } => (*request_id, source_dir.clone()),
            _ => return Err("send_collect chỉ nhận gói CollectFiles".to_string()),
        };
        let targets: Vec<String> = match machine_ids {
            Some(ids) => ids.to_vec(),
            None => self
                .connected_stations()
                .iter()
                .map(|s| s.machine_id.clone())
                .collect(),
        };
        {
            let mut guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in &targets {
                if let Some(st) = guard.get_mut(id) {
                    st.collect_sessions
                        .insert(request_id, CollectSession::new(exam, source_dir.clone()));
                }
            }
        }
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for id in &targets {
            match self.send_to_station(id, packet) {
                Ok(()) => {
                    sent += 1;
                    if exam {
                        let (number, name) =
                            station_log_identity(&self.shared, &self.room_name(), id);
                        log_activity(
                            &self.shared,
                            &self.room_name(),
                            id,
                            &number,
                            &name,
                            "exam-collect-request",
                            format!(
                                "Giáo viên thu bài chế độ kiểm tra từ '{source_dir}': chỉ xóa bài trên máy học sinh sau khi máy giáo viên nhận và kiểm chứng đủ"
                            ),
                        );
                    }
                }
                Err(err) => {
                    errors.push(format!("{id}: {err}"));
                    let mut guard =
                        self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(id) {
                        st.collect_sessions.remove(&request_id);
                    }
                }
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    /// Directory the "open collected folder" action should open: the most
    /// recent collection directory
    /// (`<collect_dir>/<room>/<date>/<HHmmss>_<id>`), or the collect root
    /// giáo viên đã chọn when nothing has been collected yet. The root
    /// is created so Explorer always has a real folder to open. The path is
    /// derived only from server state/disk, never from client input.
    pub fn collected_open_target(&self) -> PathBuf {
        // Tên phòng + generation lấy trong cùng một bản chụp; chỉ
        // clone đường dẫn trong khóa, kiểm tra/quét đĩa làm ngoài khóa
        // và chỉ trong thư mục của phòng trong bản chụp. Sau khi quét
        // đĩa kiểm lại generation: nếu giáo viên vừa chuyển phòng
        // giữa chừng thì thử lại theo phòng mới thay vì trả thư mục
        // bài thu của phòng cũ. Thử tối đa vài vòng (chuyển phòng liên
        // tục) rồi rơi về thư mục gốc của phòng hiện tại.
        for _ in 0..4 {
            let room = active_room_snapshot(&self.shared);
            let root = collect_root(
                &self.paths_settings().collect_dir,
                &self.shared.data_dir,
            );
            let latest = {
                self.shared
                    .latest_collected_dir
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            }
            .and_then(|(gen, dir)| (gen == room.generation).then_some(dir));
            let latest = latest
                .filter(|p| p.is_dir())
                .or_else(|| newest_collected_dir_on_disk(&root, &room.name));
            if active_room_snapshot(&self.shared).generation != room.generation {
                continue;
            }
            return match latest {
                Some(dir) => dir,
                None => {
                    let _ = fs::create_dir_all(&root);
                    root
                }
            };
        }
        let root = collect_root(
            &self.paths_settings().collect_dir,
            &self.shared.data_dir,
        );
        let _ = fs::create_dir_all(&root);
        root
    }

    /// Assign/edit the machine number of one station in the active room.
    /// Persisted per room+machine (survives restarts/reconnects) and
    /// pushed to the station immediately when it is online. Returns how
    /// many stations received the update (0 when offline; still saved).
    pub fn assign_machine_number(&self, machine_id: &str, number: &str) -> Result<usize, String> {
        if !validate_machine_id(machine_id) {
            return Err(format!("Mã máy không hợp lệ: {machine_id}"));
        }
        let number = validate_machine_number(number)?;
        let room = active_room_snapshot(&self.shared);
        // Khóa map chỉ giữ lúc cập nhật + chụp bản sao + lấy số thứ
        // tự; ghi đĩa nằm ngoài mọi khóa nên tra cứu số máy
        // (`machine_number_for`) không chờ I/O. Thứ tự lưu được giữ
        // bằng số thứ tự bản chụp, không bằng khóa giữ suốt lúc ghi.
        let (snapshot, seq) = {
            let mut numbers = self
                .shared
                .machine_numbers
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            numbers.insert((room.name.clone(), machine_id.to_string()), number.clone());
            let seq = self
                .shared
                .machine_numbers_seq
                .fetch_add(1, Ordering::SeqCst)
                + 1;
            (numbers.clone(), seq)
        };
        persist_machine_numbers(&self.shared, &snapshot, seq)?;
        let current = {
            let mut guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            // Chỉ đẩy xuống máy thuộc đúng generation đã gán: chuyển
            // phòng giữa chừng không ghi số máy phòng cũ lên máy trùng
            // mã của phòng mới (số đã lưu theo phòng cũ, áp khi quay lại).
            guard
                .get_mut(machine_id)
                .filter(|st| st.room_generation == room.generation)
                .map(|st| {
                    st.machine_number = number.clone();
                    (st.ready, st.bubble_enabled, st.bubble_locked, st.chat_enabled)
                })
        };
        match current {
            Some((true, enabled, locked, chat_enabled)) => {
                let packet = TeacherPacket::SetBubble {
                    request_id: 0,
                    enabled,
                    locked,
                    machine_number: number,
                    chat_enabled,
                };
                match self.send_to_station(machine_id, &packet) {
                    Ok(()) => Ok(1),
                    Err(_) => Ok(0), // saved; applied on next connect
                }
            }
            _ => Ok(0),
        }
    }

    /// Send SetBubble to the given stations (`None` = all ready). Each
    /// station keeps its own persisted machine number unless
    /// `machine_number` overrides it. Returns stations reached.
    pub fn send_bubble(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
        enabled: bool,
        locked: bool,
        machine_number: Option<&str>,
        chat_enabled: bool,
    ) -> Result<usize, String> {
        let override_number = match machine_number {
            Some(raw) if !raw.trim().is_empty() => Some(validate_machine_number(raw)?),
            _ => None,
        };
        let targets: Vec<String> = match machine_ids {
            Some(ids) => ids.to_vec(),
            None => self
                .connected_stations()
                .iter()
                .map(|s| s.machine_id.clone())
                .collect(),
        };
        let room_name = self.room_name();
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for id in targets {
            let number = override_number.clone().unwrap_or_else(|| {
                machine_number_for(&self.shared, &room_name, &id)
            });
            let packet = TeacherPacket::SetBubble {
                request_id,
                enabled,
                locked,
                machine_number: number,
                chat_enabled,
            };
            match self.send_to_station(&id, &packet) {
                Ok(()) => sent += 1,
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    /// Teacher handled the raised hand(s): clear hand/help/done/message
    /// on each reached station and show a confirmation message there.
    /// `None` targets = all ready stations. Returns stations reached.
    pub fn clear_hand_and_notify(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
    ) -> Result<usize, String> {
        let targets: Vec<String> = match machine_ids {
            Some(ids) => ids.to_vec(),
            None => self
                .connected_stations()
                .iter()
                .map(|s| s.machine_id.clone())
                .collect(),
        };
        let packet = TeacherPacket::ShowMessage {
            request_id,
            title: "Giáo viên đã ghi nhận".to_string(),
            text: "Thầy/cô đã ghi nhận yêu cầu của em.".to_string(),
        };
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for id in targets {
            match self.send_to_station(&id, &packet) {
                Ok(()) => {
                    sent += 1;
                    let mut guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&id) {
                        st.hand = false;
                        st.help = false;
                        st.done = false;
                        st.student_message.clear();
                    }
                }
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    /// Send a partial per-rule SafeGuard update (`None` targets = all
    /// ready stations; `None` rule = keep that station's current state).
    /// Each station receives one full SetRules (tag 118) merged from its
    /// own current rule state, and its stored state updates on success.
    pub fn send_rules(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
        internet_lock: Option<bool>,
        app_lock: Option<bool>,
        sensitive_keywords: Option<bool>,
        coccoc_lock: Option<bool>,
    ) -> Result<usize, String> {
        let snapshots = self.connected_stations();
        let targets: Vec<String> = match machine_ids {
            Some(ids) => ids.to_vec(),
            None => snapshots.iter().map(|s| s.machine_id.clone()).collect(),
        };
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for id in targets {
            let current = snapshots.iter().find(|s| s.machine_id == id);
            let packet = TeacherPacket::SetRules {
                request_id,
                internet_lock: internet_lock
                    .unwrap_or_else(|| current.map(|s| s.internet_lock).unwrap_or(false)),
                app_lock: app_lock
                    .unwrap_or_else(|| current.map(|s| s.app_lock).unwrap_or(true)),
                sensitive_keywords: sensitive_keywords
                    .unwrap_or_else(|| current.map(|s| s.sensitive_keywords).unwrap_or(true)),
                coccoc_lock: coccoc_lock
                    .unwrap_or_else(|| current.map(|s| s.coccoc_lock).unwrap_or(true)),
            };
            match self.send_to_station(&id, &packet) {
                Ok(()) => sent += 1,
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    pub fn send_to_all(&self, packet: &TeacherPacket) -> Result<usize, String> {
        let targets: Vec<(String, Arc<Mutex<StationWriter>>, u32)> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .filter(|(_, st)| st.ready)
                .map(|(id, st)| (id.clone(), Arc::clone(&st.writer), st.agent_capabilities))
                .collect()
        };

        if targets.is_empty() {
            return Ok(0);
        }

        let target_ids: Vec<String> = targets.iter().map(|(id, _, _)| id.clone()).collect();
        let newly_registered = register_collect_sessions(&self.shared, &target_ids, packet);
        let mut sent_ids = Vec::new();
        let mut errors = Vec::new();
        for (id, writer, agent_capabilities) in targets {
            let adapted = packet_for_agent_capabilities(packet, agent_capabilities);
            match write_teacher_packet(&writer, &adapted) {
                Ok(()) => sent_ids.push(id),
                Err(err) => {
                    if newly_registered.contains(&id) {
                        unregister_collect_sessions(
                            &self.shared,
                            &HashSet::from([id.clone()]),
                            packet,
                        );
                    }
                    errors.push(format!("{id}: {err}"));
                }
            }
        }

        if sent_ids.is_empty() && !errors.is_empty() {
            Err(format!("Không gửi được gói tin tới máy nào: {}", errors.join("; ")))
        } else {
            let sent = sent_ids.len();
            apply_sent_packet_side_effects(&self.shared, &sent_ids, packet);
            log_teacher_command(&self.shared, &sent_ids, packet);
            Ok(sent)
        }
    }

    /// Send a whole folder (already scanned into ordered `PushFile`
    /// packets by the HTTP layer: intermediate files `open_mode=none`,
    /// the last one opens the sent root folder) to the target stations.
    /// Packets go sequentially per station over its existing encrypted
    /// session, so the agent saves them in order and opens the folder
    /// exactly once at the end. One activity row per reached station
    /// (not one per file); per-file acks are de-noised via
    /// `folder_ack_info`. Returns how many stations received every file;
    /// `Err` only when no station received the complete folder.
    pub fn send_folder_packets(
        &self,
        machine_ids: Option<&[String]>,
        packets: &[TeacherPacket],
        folder_name: &str,
        total_bytes: u64,
    ) -> Result<usize, String> {
        if packets.is_empty() {
            return Err("Thư mục gửi không có tệp nào để gửi.".to_string());
        }
        // Register ack de-noising before anything reaches a station.
        {
            let mut guard = self
                .shared
                .folder_ack_info
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.retain(|_, info| info.created.elapsed() < Duration::from_secs(3600));
            for (idx, packet) in packets.iter().enumerate() {
                if let TeacherPacket::PushFile { request_id, .. } = packet {
                    guard.insert(
                        *request_id,
                        FolderAckInfo {
                            folder_name: folder_name.to_string(),
                            total_files: packets.len(),
                            is_final: idx + 1 == packets.len(),
                            created: Instant::now(),
                        },
                    );
                }
            }
        }
        let targets: Vec<(String, Arc<Mutex<StationWriter>>)> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            match machine_ids {
                Some(ids) => ids
                    .iter()
                    .filter_map(|id| {
                        guard
                            .get(id)
                            .filter(|st| st.ready)
                            .map(|st| (id.clone(), Arc::clone(&st.writer)))
                    })
                    .collect(),
                None => guard
                    .iter()
                    .filter(|(_, st)| st.ready)
                    .map(|(id, st)| (id.clone(), Arc::clone(&st.writer)))
                    .collect(),
            }
        };
        if targets.is_empty() {
            return Ok(0);
        }
        let mut sent_ids = Vec::new();
        let mut errors = Vec::new();
        for (id, writer) in targets {
            let mut station_error = None;
            for packet in packets {
                if let Err(err) = write_teacher_packet(&writer, packet) {
                    station_error = Some(err);
                    break;
                }
            }
            match station_error {
                None => sent_ids.push(id),
                Some(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent_ids.is_empty() && !errors.is_empty() {
            return Err(format!(
                "Không gửi được thư mục '{folder_name}' tới máy nào: {}",
                errors.join("; ")
            ));
        }
        let room = self.room_name();
        for machine_id in &sent_ids {
            let (machine_number, student_name) =
                station_log_identity(&self.shared, &room, machine_id);
            log_activity(
                &self.shared,
                &room,
                machine_id,
                &machine_number,
                &student_name,
                "send-folder",
                format!(
                    "Giáo viên gửi cả thư mục '{folder_name}' ({} tệp, {total_bytes} bytes) vào Desktop\\BaiTap\\{folder_name}",
                    packets.len()
                ),
            );
        }
        Ok(sent_ids.len())
    }

    pub fn shutdown(&self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        let writers: Vec<Arc<Mutex<StationWriter>>> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard.values().map(|st| Arc::clone(&st.writer)).collect()
        };
        for writer in writers {
            if let Ok(guard) = writer.lock() {
                let _ = guard.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

fn record_connection_event(shared: &ServerShared, peer_addr: &str, machine_id: &str, accepted: bool, reason: &str) {
    let id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let mut guard = shared.connection_events.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 50 { guard.pop_front(); }
    guard.push_back(ConnectionEvent {
        id,
        peer_addr: peer_addr.to_string(),
        // Untrusted until the proof checks out: strip control characters
        // and cap the length before it reaches the teacher UI log.
        machine_id: clean_display_text(machine_id, 64),
        accepted,
        kind: if accepted { "accepted".into() } else { "rejected".into() },
        reason: reason.to_string(),
    });
}

fn record_connection_event_kind(shared: &ServerShared, peer_addr: &str, machine_id: &str, kind: &str, reason: &str) {
    let id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let mut guard = shared.connection_events.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 50 { guard.pop_front(); }
    guard.push_back(ConnectionEvent {
        id,
        peer_addr: peer_addr.to_string(),
        machine_id: clean_display_text(machine_id, 64),
        accepted: kind == "accepted",
        kind: kind.to_string(),
        reason: reason.to_string(),
    });
}

/// Đăng ký phiên thu đang chờ cho gói `CollectFiles` trước khi gói
/// tới máy học sinh (chỉ `handle_file_collected` mới nhận tệp thuộc
/// phiên đã đăng ký). Phiên kiểm tra do `send_collect` đăng ký trước
/// được giữ nguyên (`or_insert`). Trả về các máy vừa được tạo phiên
/// mới, để gỡ đăng ký nếu ghi socket thất bại.
fn register_collect_sessions(
    shared: &ServerShared,
    machine_ids: &[String],
    packet: &TeacherPacket,
) -> HashSet<String> {
    let TeacherPacket::CollectFiles {
        request_id,
        source_dir,
        ..
    } = packet
    else {
        return HashSet::new();
    };
    let mut newly = HashSet::new();
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            if !st.collect_sessions.contains_key(request_id) {
                st.collect_sessions.insert(
                    *request_id,
                    CollectSession::new(false, source_dir.clone()),
                );
                newly.insert(id.clone());
            }
        }
    }
    newly
}

/// Gỡ phiên thu vừa đăng ký khi lệnh thu không gửi được tới máy.
fn unregister_collect_sessions(
    shared: &ServerShared,
    machine_ids: &HashSet<String>,
    packet: &TeacherPacket,
) {
    let TeacherPacket::CollectFiles { request_id, .. } = packet else {
        return;
    };
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            st.collect_sessions.remove(request_id);
        }
    }
}

/// Station-state side effects of a packet that was actually written to the
/// given stations: check-in pending flag and homework-collection session
/// registration. Applied only to stations the packet reached, so a failed
/// send never leaves a station stuck in "waiting for check-in".
fn apply_sent_packet_side_effects(shared: &ServerShared, machine_ids: &[String], packet: &TeacherPacket) {
    match packet {
        TeacherPacket::RequestCheckIn { .. } => {
            set_checkin_pending(shared, machine_ids, true);
        }
        TeacherPacket::CancelCheckIn { .. } => {
            set_checkin_pending(shared, machine_ids, false);
        }
        TeacherPacket::CollectFiles {
            request_id,
            source_dir,
            ..
        } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    // send_collect đã đăng ký phiên kèm cờ kiểm tra trước
                    // khi gửi; or_insert ở đây chỉ cho đường gửi trực tiếp
                    // cũ (không kiểm tra, không xóa bài).
                    st.collect_sessions
                        .entry(*request_id)
                        .or_insert_with(|| CollectSession::new(false, source_dir.clone()));
                }
            }
        }
        TeacherPacket::SetBubble {
            enabled,
            locked,
            machine_number,
            chat_enabled,
            ..
        } => {
            let room_name = active_room_snapshot(shared).name;
            let mut numbers_changed = false;
            // Chat open/close transitions for the activity log. Only a
            // real change is recorded, so the on-connect bubble push and
            // machine-number updates (chat state unchanged) stay out.
            let mut chat_transitions: Vec<(String, String, String, bool)> = Vec::new();
            {
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                for id in machine_ids {
                    if let Some(st) = guard.get_mut(id) {
                        let was_chat_enabled = st.chat_enabled;
                        st.bubble_enabled = *enabled;
                        st.bubble_locked = *locked;
                        // Mirror agent: disabling the bubble closes chat.
                        st.chat_enabled = *enabled && *chat_enabled;
                        if st.chat_enabled != was_chat_enabled {
                            chat_transitions.push((
                                id.clone(),
                                st.machine_number.clone(),
                                st.student_name.clone(),
                                st.chat_enabled,
                            ));
                        }
                        if !machine_number.trim().is_empty() {
                            st.machine_number = machine_number.trim().to_string();
                        }
                    }
                }
            }
            for (id, number, student_name, opened) in chat_transitions {
                log_activity(
                    shared,
                    &room_name,
                    &id,
                    &number,
                    &student_name,
                    if opened { "chat-open" } else { "chat-close" },
                    if opened {
                        "Giáo viên mở giao tiếp (học sinh nhắn tin được)".to_string()
                    } else {
                        "Giáo viên đóng giao tiếp (học sinh chỉ giơ tay được)".to_string()
                    },
                );
            }
            if !machine_number.trim().is_empty() {
                // Như assign_machine_number: khóa map chỉ lúc cập nhật
                // + chụp + lấy số thứ tự, ghi đĩa ngoài mọi khóa.
                let snapshot = {
                    let mut numbers = shared
                        .machine_numbers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    for id in machine_ids {
                        let key = (room_name.clone(), id.clone());
                        if numbers.get(&key).map(|v| v.as_str())
                            != Some(machine_number.trim())
                        {
                            numbers.insert(key, machine_number.trim().to_string());
                            numbers_changed = true;
                        }
                    }
                    numbers_changed.then(|| {
                        let seq = shared
                            .machine_numbers_seq
                            .fetch_add(1, Ordering::SeqCst)
                            + 1;
                        (numbers.clone(), seq)
                    })
                };
                if let Some((snapshot, seq)) = snapshot {
                    let _ = persist_machine_numbers(shared, &snapshot, seq);
                }
            }
        }
        TeacherPacket::SetHardInternetLock { enabled, .. } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    st.internet_lock = *enabled;
                }
            }
        }
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    st.internet_lock = *internet_lock;
                    st.app_lock = *app_lock;
                    st.sensitive_keywords = *sensitive_keywords;
                    st.coccoc_lock = *coccoc_lock;
                }
            }
        }
        _ => {}
    }
}

fn set_checkin_pending(shared: &ServerShared, machine_ids: &[String], pending: bool) {
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            st.checkin_pending = pending;
        }
    }
}

/// Validate a teacher-assigned machine number (bubble label): 1..=20
/// chars of letters/digits/space/`-`/`_`, trimmed. Returns the cleaned
/// value. (20 matches the wire limit MAX_MACHINE_NUMBER_CHARS.)
pub fn validate_machine_number(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim().to_string();
    if cleaned.is_empty() || cleaned.chars().count() > 20 {
        return Err("Số máy phải có 1 đến 20 ký tự.".to_string());
    }
    if !cleaned
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return Err("Số máy chỉ gồm chữ, số, khoảng trắng, '-' hoặc '_'.".to_string());
    }
    Ok(cleaned)
}

fn machine_numbers_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("machine_numbers.tsv")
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

/// Load persisted (room, machine_id) -> machine_number assignments.
/// Missing/corrupt lines are skipped; a missing file means none assigned.
fn load_machine_numbers(data_dir: &std::path::Path) -> BTreeMap<(String, String), String> {
    let mut map = BTreeMap::new();
    let Ok(text) = fs::read_to_string(machine_numbers_path(data_dir)) else {
        return map;
    };
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 3 {
            continue;
        }
        let room = unescape_tsv_field(fields[0]);
        let machine = unescape_tsv_field(fields[1]);
        if validate_machine_id(&machine) {
            if let Ok(number) = validate_machine_number(&unescape_tsv_field(fields[2])) {
                map.insert((room, machine), number);
            }
        }
    }
    map
}

/// Ghi bản chụp số máy (số thứ tự `seq` lấy trong khóa map) xuống đĩa
/// mà không giữ khóa nào trong lúc ghi: tệp tạm riêng theo `seq` nên
/// các lần ghi song song không giẫm nhau, và chỉ rename đè khi `seq`
/// còn mới hơn bản đã lưu — bản chụp cũ ghi chậm xong sau không ghi
/// ngược mất số máy mới (bản mới là siêu tập của bản cũ vì map chỉ
/// thêm/cập nhật). Khóa `machine_numbers_persisted_seq` chỉ giữ lúc
/// so thứ tự + rename. Trả `Ok` cả khi bản chụp đã bị bản mới hơn
/// thay thế (số máy vẫn đã lưu trong bản mới đó).
fn persist_machine_numbers(
    shared: &ServerShared,
    map: &BTreeMap<(String, String), String>,
    seq: u64,
) -> Result<(), String> {
    let tmp = write_machine_numbers_tmp(&shared.data_dir, map, seq)?;
    commit_machine_numbers_tmp(
        &shared.data_dir,
        &tmp,
        seq,
        &shared.machine_numbers_persisted_seq,
    )
    .map(|_| ())
}

fn write_machine_numbers_tmp(
    data_dir: &std::path::Path,
    map: &BTreeMap<(String, String), String>,
    seq: u64,
) -> Result<PathBuf, String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("Không tạo được thư mục dữ liệu: {e}"))?;
    let mut text = String::new();
    for ((room, machine), number) in map {
        text.push_str(&format!(
            "{}\t{}\t{}\n",
            escape_tsv_field(room),
            escape_tsv_field(machine),
            escape_tsv_field(number)
        ));
    }
    let tmp = data_dir.join(format!("machine_numbers.tsv.tmp.{seq}"));
    if let Err(e) = fs::write(&tmp, text.as_bytes()) {
        // Ghi dở dang cũng không để lại tệp tạm rác.
        let _ = fs::remove_file(&tmp);
        return Err(format!("Không ghi được tệp số máy tạm: {e}"));
    }
    Ok(tmp)
}

/// Rename tệp tạm thành tệp số máy chính nếu `seq` mới hơn bản đã
/// lưu; bản cũ hơn bị xóa tệp tạm và coi như đã lưu xong (`false`).
fn commit_machine_numbers_tmp(
    data_dir: &std::path::Path,
    tmp: &std::path::Path,
    seq: u64,
    persisted_seq: &Mutex<u64>,
) -> Result<bool, String> {
    let mut persisted = persisted_seq.lock().unwrap_or_else(|e| e.into_inner());
    if seq <= *persisted {
        drop(persisted);
        let _ = fs::remove_file(tmp);
        return Ok(false);
    }
    if let Err(e) = fs::rename(tmp, machine_numbers_path(data_dir)) {
        // Rename lỗi (đĩa đầy, tệp đích bị khóa...): dọn tệp tạm
        // `.tmp.{seq}` để không rác dần trong thư mục dữ liệu, và
        // KHÔNG tăng `persisted` để lần lưu sau vẫn thử lại được.
        drop(persisted);
        let _ = fs::remove_file(tmp);
        return Err(format!("Không lưu được số máy: {e}"));
    }
    *persisted = seq;
    Ok(true)
}

fn machine_number_for(shared: &ServerShared, room_name: &str, machine_id: &str) -> String {
    shared
        .machine_numbers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(room_name.to_string(), machine_id.to_string()))
        .cloned()
        .unwrap_or_default()
}

/// Append one entry to the classroom event log served at `/api/acks`
/// (the teacher UI renders these as log lines). `room_generation` là
/// generation của kết nối gửi gói (bản chụp phòng lúc bắt tay), không
/// phải generation đang phục vụ lúc ghi: gói phòng cũ xử lý dở qua
/// lúc chuyển phòng mang generation cũ và bị `recent_acks` lọc khỏi
/// phòng mới.
fn push_classroom_log(
    shared: &ServerShared,
    room_generation: u64,
    machine_id: &str,
    request_id: u64,
    ok: bool,
    summary: String,
) {
    let mut acks = shared.global_acks.lock().unwrap_or_else(|e| e.into_inner());
    if acks.len() >= MAX_GLOBAL_ACKS {
        acks.remove(0);
    }
    acks.push((room_generation, machine_id.to_string(), request_id, ok, summary));
}

/// Routine screenshot/stream/remote-input acknowledgments must not flood
/// the classroom log: the keepalive RequestThumb alone acks every ~10 s
/// per station, and remote mouse moves ack continuously. Only successful
/// routine acks are filtered — failures/warnings always reach the log,
/// and `last_ack` on the station is still updated by the caller. The same
/// filter guards the persistent activity log (see `records`).
fn ack_is_routine_noise(ok: bool, summary: &str) -> bool {
    crate::records::ack_is_routine_noise(ok, summary)
}

/// Append one row to the persistent activity log
/// (`data_dir/NhatKyHoatDong/<phòng>/<ngày>.tsv`). Best-effort: a disk
/// error is reported on stderr, never breaks the lesson flow, and the
/// room code/secret is never part of a row.
fn log_activity(
    shared: &ServerShared,
    room: &str,
    machine_id: &str,
    machine_number: &str,
    student_name: &str,
    kind: &str,
    detail: String,
) {
    let entry = ActivityEntry {
        at: LocalDateTime::now_local().iso,
        room: room.to_string(),
        machine_id: machine_id.to_string(),
        machine_number: machine_number.to_string(),
        student_name: student_name.to_string(),
        kind: kind.to_string(),
        detail,
    };
    let _guard = shared.records_mutex.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = shared.records.append_activity(&entry) {
        eprintln!("[QLPM-AI] Không ghi được nhật ký hoạt động: {err}");
    }
}

/// `(machine_number, student_name)` snapshot for activity rows; falls back
/// to the persisted machine number when the station just disconnected.
fn station_log_identity(shared: &ServerShared, room: &str, machine_id: &str) -> (String, String) {
    // Không khóa machine_numbers trong lúc giữ khóa stations.
    let online = {
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .map(|st| (st.machine_number.clone(), st.student_name.clone()))
    };
    online.unwrap_or_else(|| (machine_number_for(shared, room, machine_id), String::new()))
}

/// Classify a teacher packet that was successfully sent, for the activity
/// log. `None` = routine noise that must not be recorded: screenshot
/// requests, stream mode, remote input, handshake packets, and bubble
/// state (chat open/close transitions are logged separately in
/// `apply_sent_packet_side_effects`, so machine-number pushes and the
/// on-connect bubble stay out).
fn teacher_command_activity(packet: &TeacherPacket) -> Option<(&'static str, String)> {
    let on_off = |v: bool| if v { "bật" } else { "tắt" };
    match packet {
        TeacherPacket::LaunchApp { program, .. } => {
            Some(("teacher-command", format!("Giáo viên mở ứng dụng: {program}")))
        }
        TeacherPacket::CloseApp { process_name, .. } => {
            Some(("teacher-command", format!("Giáo viên đóng ứng dụng: {process_name}")))
        }
        TeacherPacket::CloseAllStudentApps { .. } => Some((
            "teacher-command",
            "Giáo viên đóng tất cả ứng dụng học sinh".to_string(),
        )),
        TeacherPacket::ClearDesktop { .. } => {
            Some(("teacher-command", "Giáo viên dọn màn hình Desktop".to_string()))
        }
        TeacherPacket::PushFile {
            dest_subdir,
            filename,
            data,
            open_mode,
            ..
        } => Some((
            "send-file",
            format!(
                "Giáo viên gửi tệp '{filename}' vào thư mục '{dest_subdir}' ({} bytes, {})",
                data.len(),
                match *open_mode {
                    qlpm_common::wire::PUSH_OPEN_FILE => "gửi + mở file",
                    qlpm_common::wire::PUSH_OPEN_FOLDER => "gửi + mở thư mục chứa",
                    _ => "chỉ gửi",
                }
            ),
        )),
        TeacherPacket::CollectFiles { source_dir, .. } => Some((
            "collect-request",
            format!("Giáo viên thu bài từ thư mục '{source_dir}'"),
        )),
        TeacherPacket::Power {
            mode, delay_secs, ..
        } => match mode {
            1 => Some((
                "power-shutdown",
                format!("Giáo viên tắt máy (sau {delay_secs} giây)"),
            )),
            2 => Some((
                "power-restart",
                format!("Giáo viên khởi động lại máy (sau {delay_secs} giây)"),
            )),
            _ => Some((
                "power-cancel",
                "Giáo viên hủy lệnh tắt/khởi động lại máy".to_string(),
            )),
        },
        TeacherPacket::SetHardInternetLock { enabled, .. } => Some((
            if *enabled { "internet-lock" } else { "internet-unlock" },
            if *enabled {
                "Giáo viên khóa Internet".to_string()
            } else {
                "Giáo viên mở khóa Internet".to_string()
            },
        )),
        TeacherPacket::SetScreenLock { locked, message, .. } => Some((
            if *locked { "lock" } else { "unlock" },
            if *locked {
                format!("Giáo viên khóa màn hình: {message}")
            } else {
                "Giáo viên mở khóa màn hình".to_string()
            },
        )),
        TeacherPacket::RequestCheckIn { .. } => Some((
            "checkin-request",
            "Giáo viên yêu cầu điểm danh".to_string(),
        )),
        TeacherPacket::CancelCheckIn { .. } => Some((
            "checkin-cancel",
            "Giáo viên hủy yêu cầu điểm danh".to_string(),
        )),
        TeacherPacket::ShowMessage { title, text, .. } => {
            if title == "Giáo viên đã ghi nhận" {
                Some((
                    "hand-clear",
                    "Giáo viên đã ghi nhận giơ tay/yêu cầu của học sinh".to_string(),
                ))
            } else {
                Some((
                    "teacher-message",
                    format!("Giáo viên gửi thông báo '{title}': {text}"),
                ))
            }
        }
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => Some((
            "rules",
            format!(
                "Giáo viên đặt quy tắc: khóa Internet {}, khóa phần mềm {}, từ khóa nhạy cảm {}, khóa Cốc Cốc {}",
                on_off(*internet_lock),
                on_off(*app_lock),
                on_off(*sensitive_keywords),
                on_off(*coccoc_lock)
            ),
        )),
        TeacherPacket::SetUsbLock { locked, .. } => Some((
            if *locked { "usb-lock" } else { "usb-unlock" },
            if *locked {
                "Giáo viên khóa USB lưu trữ".to_string()
            } else {
                "Giáo viên mở khóa USB lưu trữ".to_string()
            },
        )),
        TeacherPacket::DeleteCollectedFiles {
            relative_paths, ..
        } => Some((
            "exam-delete-request",
            format!(
                "Máy giáo viên đã kiểm chứng bài thu và gửi lệnh xóa {} tệp đã thu trên máy học sinh (chế độ kiểm tra)",
                relative_paths.len()
            ),
        )),
        TeacherPacket::Challenge { .. }
        | TeacherPacket::Welcome { .. }
        | TeacherPacket::RequestThumb { .. }
        | TeacherPacket::SetStreamMode { .. }
        | TeacherPacket::RemoteInput { .. }
        | TeacherPacket::SetBubble { .. } => None,
    }
}

/// Record a successfully sent teacher command once per reached station.
fn log_teacher_command(shared: &ServerShared, machine_ids: &[String], packet: &TeacherPacket) {
    let Some((kind, detail)) = teacher_command_activity(packet) else {
        return;
    };
    let room = active_room_snapshot(shared).name;
    for machine_id in machine_ids {
        let (machine_number, student_name) = station_log_identity(shared, &room, machine_id);
        log_activity(
            shared,
            &room,
            machine_id,
            &machine_number,
            &student_name,
            kind,
            detail.clone(),
        );
    }
}

/// Apply one StudentEvent (bubble) to the station state. Returns
/// `(log_ok, classroom-log line, activity kind)` for meaningful events
/// (hand raise/lower, help, done, message); clearing an already-clear
/// state and unknown kinds stay out of the log. Messages are only
/// accepted while chat_enabled; hand-raise is always accepted.
fn apply_student_event(
    st: &mut StationState,
    kind: u8,
    text: &str,
) -> Option<(bool, String, &'static str)> {
    let who = if st.student_name.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", st.student_name.trim())
    };
    // Hand/help/done are always accepted; attached text only counts as a
    // student message while chat is enabled for this station.
    let text = if st.chat_enabled { text } else { "" };
    let with_text = |base: String| {
        if text.is_empty() {
            base
        } else {
            format!("{base}: {text}")
        }
    };
    let log_line = match kind {
        STUDENT_EVENT_RAISE_HAND => {
            st.hand = true;
            if !text.is_empty() {
                st.student_message = text.to_string();
            }
            Some((true, with_text(format!("✋ Giơ tay{who}")), "hand-raise"))
        }
        STUDENT_EVENT_DONE => {
            st.done = true;
            if !text.is_empty() {
                st.student_message = text.to_string();
            }
            Some((true, with_text(format!("✅ Đã làm xong{who}")), "done"))
        }
        STUDENT_EVENT_NEED_HELP => {
            st.help = true;
            if !text.is_empty() {
                st.student_message = text.to_string();
            }
            Some((true, with_text(format!("🆘 Cần hỗ trợ{who}")), "need-help"))
        }
        STUDENT_EVENT_MESSAGE => {
            if !st.chat_enabled {
                // Chat is off for this station: drop the message, keep a
                // light warning in the classroom log, change no state.
                return Some((
                    false,
                    format!("⚠ Tin nhắn học sinh{who} bị bỏ qua vì giao tiếp đang tắt cho máy này."),
                    "message-blocked",
                ));
            }
            st.student_message = text.to_string();
            if text.is_empty() {
                None
            } else {
                Some((true, format!("💬 Tin nhắn học sinh{who}: {text}"), "message"))
            }
        }
        STUDENT_EVENT_CLEAR => {
            // Lowering a raised hand (or clearing help/done/message) is
            // a real lesson event; clearing an already-clear bubble is not.
            let was_raised = st.hand || st.help || st.done || !st.student_message.is_empty();
            st.hand = false;
            st.help = false;
            st.done = false;
            st.student_message.clear();
            if was_raised {
                Some((true, format!("Hạ tay{who}"), "hand-lower"))
            } else {
                None
            }
        }
        _ => return None,
    };
    st.student_event_at = utc_timestamp_iso();
    log_line
}

/// Newest `BaiDaThu/<room>/<YYYY-MM-DD>/<HHmmss>_<machine_id>` directory
/// already on disk for `room_name` only (e.g. collected before a server
/// restart), by mtime. Other rooms' collections are never returned.
fn newest_collected_dir_on_disk(
    root: &std::path::Path,
    room_name: &str,
) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let room_dir = root.join(room_dir_name(room_name));
    for room in [room_dir] {
        let Ok(dates) = fs::read_dir(&room) else { continue };
        for date in dates.flatten() {
            let Ok(sessions) = fs::read_dir(date.path()) else { continue };
            for session in sessions.flatten() {
                let path = session.path();
                if !path.is_dir() {
                    continue;
                }
                let mtime = session
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                    best = Some((mtime, path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Classify a failed pre-Hello handshake read into a teacher-readable
/// reason that distinguishes a handshake timeout (TCP connected but no
/// Hello arrived) from the peer simply going away or sending garbage.
/// Pure string mapping so it is unit-testable without waiting out the
/// real 10 s handshake deadline.
fn handshake_failure_reason(err: &str) -> String {
    if err.contains("Quá hạn") {
        format!(
            "Quá hạn chờ bắt tay (handshake timeout {} giây): máy học sinh đã kết nối TCP nhưng không gửi Hello xác thực.",
            HANDSHAKE_TIMEOUT.as_secs()
        )
    } else if err.contains("Kết nối đã đóng") {
        "Máy học sinh đóng kết nối trước khi gửi Hello xác thực.".to_string()
    } else if err.contains("khung quá lớn") {
        "Máy học sinh gửi khung dữ liệu quá lớn/không hợp lệ trong lúc bắt tay.".to_string()
    } else if err.contains("Server đang tắt") {
        "Máy giáo viên đang tắt trong lúc bắt tay.".to_string()
    } else {
        format!("Lỗi đọc dữ liệu bắt tay từ máy học sinh: {err}")
    }
}

/// Sửa điểm danh có cập nhật tên đang hiện trên thẻ máy không: chỉ khi
/// dòng thuộc hôm nay, phòng đang phục vụ và đúng tiết hiện tại (suy từ
/// giờ như lúc điểm danh). Sửa dòng tiết cũ chỉ sửa danh sách đã lưu,
/// không ghi đè tên học sinh của tiết đang học.
fn attendance_edit_updates_display(
    entry: &AttendanceEntry,
    now: &LocalDateTime,
    active_room_name: &str,
) -> bool {
    entry.date == now.date
        && entry.room == active_room_name
        && entry.period == period_for_time(now.hour, now.minute)
}

/// Gói đúng khả năng agent đã quảng bá trong Hello. Agent cũ (không có
/// `AGENT_CAP_DELETE_COLLECTED_CHECKS`) nhận `DeleteCollectedFiles`
/// không `checks` — encode thành khung dạng cũ kết thúc sau
/// `relative_paths`, agent cũ xóa theo đường dẫn như trước thay vì báo
/// byte thừa và ngắt phiên. Agent mới giữ nguyên `checks` để chỉ xóa
/// tệp còn khớp size/SHA-256 đã thu. Mọi gói khác giữ nguyên.
fn packet_for_agent_capabilities(
    packet: &TeacherPacket,
    agent_capabilities: u32,
) -> std::borrow::Cow<'_, TeacherPacket> {
    match packet {
        TeacherPacket::DeleteCollectedFiles {
            request_id,
            source_dir,
            relative_paths,
            checks,
        } if !checks.is_empty()
            && agent_capabilities & AGENT_CAP_DELETE_COLLECTED_CHECKS == 0 =>
        {
            std::borrow::Cow::Owned(TeacherPacket::DeleteCollectedFiles {
                request_id: *request_id,
                source_dir: source_dir.clone(),
                relative_paths: relative_paths.clone(),
                checks: Vec::new(),
            })
        }
        _ => std::borrow::Cow::Borrowed(packet),
    }
}

fn write_teacher_packet(
    writer: &Arc<Mutex<StationWriter>>,
    packet: &TeacherPacket,
) -> Result<(), String> {
    let mut guard = writer
        .lock()
        .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
    let plaintext = packet.encode();
    // Kiểm tra kích thước TRƯỚC khi seal: seal() tăng counter AEAD, nên
    // nếu seal xong mới phát hiện khung vượt MAX_FRAME_BYTES và không
    // gửi, counter phía teacher lệch một nhịp so với agent và mọi khung
    // sau đều không xác thực được (ngắt phiên). Khung trên dây là
    // ciphertext + thẻ AEAD 16 byte.
    if plaintext.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES {
        return Err(format!(
            "Khung dữ liệu vượt quá giới hạn {} bytes ({} bytes sau mã hóa); chưa gửi gói nào, phiên vẫn nguyên",
            MAX_FRAME_BYTES,
            plaintext.len().saturating_add(AEAD_TAG_BYTES)
        ));
    }
    let sealed = guard.session.seal(&plaintext);
    write_frame(&mut guard.stream, &sealed)?;
    guard
        .stream
        .flush()
        .map_err(|e| format!("Lỗi flush gói tin TCP: {e}"))?;
    Ok(())
}

fn active_room_snapshot(shared: &ServerShared) -> ActiveRoom {
    shared
        .active_room
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn run_udp_beacon(shared: Arc<ServerShared>, udp_port: u16) {
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = socket.set_broadcast(true);
    // Send on every subnet broadcast, not only 255.255.255.255, which
    // Windows may route through a virtual/VPN adapter (real-test
    // failure mode 26/12/2026).
    let targets = broadcast_targets();

    while !shared.shutdown.load(Ordering::SeqCst) {
        // Fresh timestamp + nonce each second; the beacon is HMAC-signed and
        // never contains the room secret itself. Read the active room each
        // round so a room switch is announced within a second.
        let room = active_room_snapshot(&shared);
        let beacon = TeacherBeacon {
            tcp_port: shared.bound_tcp_port,
            teacher_label: room.name.clone(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            nonce_hex: hex_encode(&random_bytes(16)),
        };
        let payload = beacon.encode_with_secret(&room.derived_key);
        let announce = encode_room_announcement(&room.name, shared.bound_tcp_port);
        for target in &targets {
            let _ = socket.send_to(payload.as_bytes(), (*target, udp_port));
            let _ = socket.send_to(announce.as_bytes(), (*target, udp_port));
        }
        for _ in 0..10 {
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Plain room announcement for the student installer scan: always the
/// *active* room, so after a switch students only see the new lab.
fn announcement_payload(shared: &ServerShared) -> String {
    encode_room_announcement(&active_room_snapshot(shared).name, shared.bound_tcp_port)
}

fn signed_beacon_payload(shared: &ServerShared) -> String {
    let room = active_room_snapshot(shared);
    TeacherBeacon {
        tcp_port: shared.bound_tcp_port,
        teacher_label: room.name,
        timestamp: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        nonce_hex: hex_encode(&random_bytes(16)),
    }.encode_with_secret(&room.derived_key)
}

/// Answer active discovery probes with a signed beacon, unicast to the
/// student. The reply matches the student's outbound UDP flow, so it
/// passes the student firewall even on a Public network profile where
/// inbound broadcast is filtered.
fn run_udp_probe_responder(shared: Arc<ServerShared>, udp_port: u16) {
    let socket = match UdpSocket::bind(("0.0.0.0", udp_port)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[QLPM-AI] Không mở được cổng UDP {udp_port} trả lời dò máy giáo viên: {e}");
            return;
        }
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 2048];
    while !shared.shutdown.load(Ordering::SeqCst) {
        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if is_discovery_probe(text) {
                        {
                            let mut seen = shared.probe_seen.lock().unwrap_or_else(|e| e.into_inner());
                            let ip = src.ip().to_string();
                            let due = seen.get(&ip).map(|t| t.elapsed() >= Duration::from_secs(30)).unwrap_or(true);
                            if due {
                                seen.insert(ip, Instant::now());
                                drop(seen);
                                record_connection_event_kind(&shared, &src.to_string(), "", "probe",
                                    "Đã nhận tín hiệu dò phòng từ máy học sinh/bộ cài; đang chờ agent kết nối điều khiển và xác thực.");
                            }
                        }
                        let payload = signed_beacon_payload(&shared);
                        let _ = socket.send_to(payload.as_bytes(), src);
                        // Student installer scan sees only the active room.
                        let announce = announcement_payload(&shared);
                        let _ = socket.send_to(announce.as_bytes(), src);
                    }
                }
            }
            Err(_) => {}
        }
    }
}

fn run_accept_loop(listener: TcpListener, shared: Arc<ServerShared>) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if shared.active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    shared.active_connections.fetch_sub(1, Ordering::SeqCst);
                    eprintln!(
                        "[QLPM-AI] Từ chối kết nối từ {peer}: vượt quá {MAX_CONNECTIONS} kết nối đồng thời"
                    );
                    record_connection_event(
                        &shared,
                        &peer.to_string(),
                        "",
                        false,
                        &format!("Vượt quá {MAX_CONNECTIONS} kết nối đồng thời; máy giáo viên từ chối kết nối mới."),
                    );
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                let client_shared = Arc::clone(&shared);
                let spawned = thread::Builder::new()
                    .name("qlpm-student-conn".to_string())
                    .spawn(move || {
                        handle_client(stream, Arc::clone(&client_shared));
                        client_shared
                            .active_connections
                            .fetch_sub(1, Ordering::SeqCst);
                    });
                if spawned.is_err() {
                    shared.active_connections.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                if shared.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Buffered length-prefixed frame reader that preserves partial frames across
/// read timeouts, so a heartbeat deadline can be enforced without losing data.
struct FrameReader {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl FrameReader {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            buf: Vec::new(),
        }
    }

    /// Read one frame, giving up at `deadline` (or on server shutdown).
    fn next_frame(
        &mut self,
        deadline: Instant,
        shared: &ServerShared,
    ) -> Result<Vec<u8>, String> {
        loop {
            if self.buf.len() >= 4 {
                let len = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]])
                    as usize;
                if len > MAX_FRAME_BYTES {
                    return Err(format!("Từ chối khung quá lớn: {len} bytes"));
                }
                if self.buf.len() >= 4 + len {
                    let frame: Vec<u8> = self.buf.drain(..4 + len).skip(4).collect();
                    return Ok(frame);
                }
            }
            let mut chunk = [0u8; 64 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("Kết nối đã đóng".to_string()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut
                        || e.kind() == io::ErrorKind::Interrupted =>
                {
                    if Instant::now() >= deadline {
                        return Err("Quá hạn chờ khung dữ liệu/heartbeat".to_string());
                    }
                    if shared.shutdown.load(Ordering::SeqCst) {
                        return Err("Server đang tắt".to_string());
                    }
                }
                Err(e) => return Err(format!("Lỗi đọc TCP: {e}")),
            }
        }
    }
}

fn handle_client(stream: TcpStream, shared: Arc<ServerShared>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    // Short read timeout so FrameReader can enforce deadlines; writes are
    // bounded so one stuck station cannot block commands indefinitely.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

    let peer_addr = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut writer_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = writer_stream.set_write_timeout(Some(WRITE_TIMEOUT));

    // --- Challenge-response handshake (C1/C3) ---
    let server_nonce = hex_encode(&random_bytes(16));
    let challenge = TeacherPacket::Challenge {
        server_nonce: server_nonce.clone(),
    };
    if challenge.write_to(&mut writer_stream).is_err() || writer_stream.flush().is_err() {
        eprintln!("[QLPM-AI] Từ chối kết nối từ {peer_addr}: không gửi được Challenge xác thực");
        record_connection_event(&shared, &peer_addr, "", false,
            "Không gửi được thử thách xác thực (Challenge) tới máy học sinh.");
        return;
    }

    let mut reader = FrameReader::new(stream);
    let hello_frame = match reader.next_frame(Instant::now() + HANDSHAKE_TIMEOUT, &shared) {
        Ok(frame) => frame,
        Err(err) => {
            // Distinguish handshake timeout from a peer that vanished:
            // both used to disappear silently, leaving an empty grid with
            // no diagnosable trace on the teacher side.
            let reason = handshake_failure_reason(&err);
            eprintln!("[QLPM-AI] Từ chối kết nối từ {peer_addr}: {reason}");
            record_connection_event(&shared, &peer_addr, "", false, &reason);
            let _ = writer_stream.shutdown(Shutdown::Both);
            return;
        }
    };
    let (machine_id, hostname_raw, student_raw, mac_raw, agent_nonce, proof) =
        match AgentPacket::decode(&hello_frame) {
            Ok(AgentPacket::Hello {
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            }) => (
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            ),
            _ => {
                eprintln!(
                    "[QLPM-AI] Từ chối kết nối từ {peer_addr}: gói đầu tiên không phải Hello hợp lệ"
                );
                record_connection_event(&shared, &peer_addr, "", false,
                    "Gói đầu tiên máy học sinh gửi không phải Hello hợp lệ (sai phiên bản hoặc dữ liệu hỏng).");
                let _ = writer_stream.shutdown(Shutdown::Both);
                return;
            }
        };

    // Cờ khả năng nối cuối Hello (agent cũ = 0): quyết định gói xóa bài
    // kiểm tra có kèm checks hay gửi dạng cũ cho agent này.
    let agent_capabilities = hello_capabilities(&hello_frame);
    let hostname = sanitize_limited_text(&hostname_raw, 128);
    let student_name = sanitize_limited_text(&student_raw, 128);
    let mac_address = sanitize_limited_text(&mac_raw, 32).filter(|mac| {
        mac.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'.'))
    });
    let nonce_ok = hex_decode(&agent_nonce)
        .map(|n| (8..=64).contains(&n.len()))
        .unwrap_or(false);
    // Authenticate against the room active at handshake time. If the
    // teacher switches rooms mid-handshake, the generation check below
    // rejects this connection instead of letting an old-room student in.
    let room = active_room_snapshot(&shared);
    let expected_proof = agent_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id);
    let proof_ok = ct_eq(proof.as_bytes(), expected_proof.as_bytes());

    if !validate_machine_id(&machine_id)
        || hostname.is_none()
        || student_name.is_none()
        || mac_address.is_none()
        || !nonce_ok
        || !proof_ok
    {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối từ {peer_addr}: Hello không hợp lệ hoặc sai proof (machine_id hợp lệ: {})",
            validate_machine_id(&machine_id)
        );
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            if proof_ok { "Thông tin máy học sinh không hợp lệ (machine_id/tên máy/MAC)." }
            else { "Sai mã phòng: máy học sinh đang dùng mã phòng khác với máy giáo viên." });
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }
    let hostname = hostname.unwrap();
    let student_name = student_name.unwrap();
    let mac_address = mac_address.unwrap();
    // Last known display name for the disconnect activity row (the
    // station entry itself may already be gone after a room switch).
    let mut display_name = student_name.clone();

    // Installer diagnostics authenticate with a throwaway DIAG identity.
    // They prove network + room code only; registering them as a station
    // polluted the grid/log and masked whether the real agent connected.
    if machine_id.starts_with("DIAG-") && hostname == "KiemTraKetNoi" {
        let welcome = TeacherPacket::Welcome {
            accepted: true,
            message: "Kiểm tra kết nối đạt (không đăng ký máy trạm).".to_string(),
            thumb_interval_ms: 0,
            server_nonce: server_nonce.clone(),
            proof: teacher_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id),
        };
        let _ = welcome.write_to(&mut writer_stream);
        let _ = writer_stream.flush();
        record_connection_event_kind(&shared, &peer_addr, &machine_id, "diagnostic",
            "Bộ cài kiểm tra kết nối đạt; đây không phải agent thật và không đăng ký vào lưới máy trạm.");
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }

    if active_room_snapshot(&shared).generation != room.generation {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối từ {peer_addr}: phòng đã chuyển trong lúc bắt tay, máy học sinh thuộc phòng cũ."
        );
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            "Phòng đã chuyển trong lúc bắt tay; máy học sinh thuộc phòng cũ nên không kết nối vào phòng mới.");
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }

    let session = SecureSession::new(&room.derived_key, &agent_nonce, &server_nonce, true);
    let writer = Arc::new(Mutex::new(StationWriter {
        stream: writer_stream,
        session: session.clone(),
    }));
    let conn_id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);

    // Tra số máy đã lưu TRƯỚC khi khóa stations: không lồng khóa
    // machine_numbers trong khóa stations. An toàn vì số máy được
    // đọc lại và đồng bộ vào station ngay trước khi bật `ready`
    // (xem dưới, cùng giá trị đẩy xuống bong bóng): giáo viên gán số
    // trong lúc máy đang bắt tay vẫn được áp, không kẹt số cũ.
    let machine_number = machine_number_for(&shared, &room.name, &machine_id);
    // Reserve the machine_id atomically. A duplicate that is already online is
    // REJECTED (the existing station is never kicked off).
    let duplicate = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if guard.contains_key(&machine_id) {
            true
        } else {
            guard.insert(
                machine_id.clone(),
                StationState {
                    conn_id,
                    agent_capabilities,
                    room_generation: room.generation,
                    machine_id: machine_id.clone(),
                    hostname,
                    user_name: student_name.clone(),
                    student_name,
                    mac_address,
                    peer_addr: peer_addr.clone(),
                    active_app: String::new(),
                    window_title: String::new(),
                    cpu_pct: 0,
                    ram_pct: 0,
                    locked: false,
                    running_apps: Vec::new(),
                    latest_thumb: None,
                    thumb_seq: 0,
                    violations_count: 0,
                    collected_files: Vec::new(),
                    last_ack: None,
                    hand: false,
                    help: false,
                    done: false,
                    student_message: String::new(),
                    student_event_at: String::new(),
                    checkin_pending: false,
                    collected_dir: String::new(),
                    last_collect_summary: String::new(),
                    machine_number,
                    bubble_enabled: false,
                    bubble_locked: false,
                    chat_enabled: false,
                    // Defaults mirror the agent's always-on SafeGuard:
                    // hard internet lock off until the teacher enables it,
                    // app/keyword/CocCoc guards on.
                    internet_lock: false,
                    app_lock: true,
                    sensitive_keywords: true,
                    coccoc_lock: true,
                    usb_locked: false,
                    usb_lock_error: String::new(),
                    collect_sessions: BTreeMap::new(),
                    ready: false,
                    writer: Arc::clone(&writer),
                },
            );
            false
        }
    };

    let teacher_proof_value =
        teacher_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id);

    if duplicate {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối trùng machine_id '{machine_id}' từ {peer_addr}: máy đang online, giữ nguyên máy cũ"
        );
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            "Trùng mã máy (machine_id) với một máy đang online.");
        let reject = TeacherPacket::Welcome {
            accepted: false,
            message: "Từ chối kết nối: machine_id đang online từ một kết nối khác.".to_string(),
            thumb_interval_ms: 0,
            server_nonce: server_nonce.clone(),
            proof: teacher_proof_value,
        };
        if let Ok(mut guard) = writer.lock() {
            let _ = reject.write_to(&mut guard.stream);
            let _ = guard.stream.flush();
            let _ = guard.stream.shutdown(Shutdown::Both);
        }
        return;
    }

    let welcome = TeacherPacket::Welcome {
        accepted: true,
        message: "Chào mừng kết nối QLPM-AI".to_string(),
        thumb_interval_ms: 2500,
        server_nonce: server_nonce.clone(),
        proof: teacher_proof_value,
    };
    let welcome_sent = match writer.lock() {
        Ok(mut guard) => {
            welcome.write_to(&mut guard.stream).is_ok() && guard.stream.flush().is_ok()
        }
        Err(_) => false,
    };
    if !welcome_sent {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if guard.get(&machine_id).map(|st| st.conn_id) == Some(conn_id) {
            guard.remove(&machine_id);
        }
        drop(guard);
        eprintln!(
            "[QLPM-AI] Từ chối kết nối '{machine_id}' từ {peer_addr}: không gửi được Welcome xác thực"
        );
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            "Xác thực đúng nhưng không gửi được Welcome tới máy học sinh (kết nối đã đứt).");
        return;
    }
    println!("[QLPM-AI] Máy học sinh '{machine_id}' ({peer_addr}) đã kết nối và xác thực thành công.");
    record_connection_event(&shared, &peer_addr, &machine_id, true, "Kết nối và xác thực thành công.");
    // Đọc lại số máy ngoài khóa stations và đồng bộ vào station cùng
    // lúc bật ready: bao phủ trường hợp giáo viên vừa gán số trong
    // lúc bắt tay (bản tra trước khi khóa stations ở trên có thể đã
    // cũ). Cùng một giá trị dùng cho nhật ký và bong bóng dưới đây.
    let machine_number = machine_number_for(&shared, &room.name, &machine_id);
    // Only now may commands be dispatched to this station (Welcome is first).
    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get_mut(&machine_id) {
            if st.conn_id == conn_id {
                st.machine_number = machine_number.clone();
                st.ready = true;
            }
        }
    }
    log_activity(
        &shared,
        &room.name,
        &machine_id,
        &machine_number,
        &display_name,
        "connected",
        "Kết nối và xác thực thành công.".to_string(),
    );

    // On (re)connect, push the bubble with the persisted machine number
    // for this room+machine; chat starts disabled every session (hand
    // raise still works), bubble itself shown and unlocked by default.
    {
        let packet = TeacherPacket::SetBubble {
            request_id: 0,
            enabled: true,
            locked: false,
            machine_number,
            chat_enabled: false,
        };
        if write_teacher_packet(&writer, &packet).is_ok() {
            apply_sent_packet_side_effects(&shared, &[machine_id.clone()], &packet);
        } else {
            record_connection_event_kind(
                &shared,
                &peer_addr,
                &machine_id,
                "warning",
                "Máy đã kết nối nhưng không gửi được trạng thái bong bóng/số máy ban đầu.",
            );
        }
    }

    // Keepalive: agent coi 30s không nhận khung nào là mất phiên (C12),
    // nên server gửi RequestThumb định kỳ 10s cho từng máy đang online.
    {
        let keepalive_shared = Arc::clone(&shared);
        let keepalive_writer = Arc::clone(&writer);
        let keepalive_machine = machine_id.clone();
        let _ = thread::Builder::new()
            .name("qlpm-keepalive".to_string())
            .spawn(move || loop {
                for _ in 0..100 {
                    if keepalive_shared.shutdown.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                let still_online = {
                    let guard = keepalive_shared
                        .stations
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    guard
                        .get(&keepalive_machine)
                        .map(|st| st.conn_id == conn_id && st.ready)
                        .unwrap_or(false)
                };
                if !still_online {
                    return;
                }
                if write_teacher_packet(
                    &keepalive_writer,
                    &TeacherPacket::RequestThumb { request_id: 0 },
                )
                .is_err()
                {
                    return;
                }
            });
    }

    // --- Encrypted session loop; heartbeat deadline 30s (C12-server) ---
    let mut read_session = session;
    let mut last_heartbeat = Instant::now();
    let mut disconnect_reason = "máy giáo viên đang tắt".to_string();
    while !shared.shutdown.load(Ordering::SeqCst) {
        if active_room_snapshot(&shared).generation != room.generation {
            disconnect_reason = "giáo viên đã chuyển sang phòng khác".to_string();
            break;
        }
        let frame = match reader.next_frame(last_heartbeat + HEARTBEAT_DEADLINE, &shared) {
            Ok(frame) => frame,
            Err(err) => {
                disconnect_reason = if err.contains("Quá hạn") {
                    format!(
                        "quá hạn heartbeat {} giây, máy học sinh không còn phản hồi",
                        HEARTBEAT_DEADLINE.as_secs()
                    )
                } else {
                    err
                };
                break;
            }
        };
        let plaintext = match read_session.open(&frame) {
            Ok(pt) => pt,
            Err(err) => {
                disconnect_reason = format!("giải mã phiên thất bại: {err}");
                break;
            }
        };
        let packet = match AgentPacket::decode(&plaintext) {
            Ok(pkt) => {
                // Any authenticated, decryptable packet proves liveness;
                // thumbnails/acks must not let a live agent be evicted
                // merely because its background heartbeat thread is busy.
                last_heartbeat = Instant::now();
                pkt
            }
            Err(err) => {
                disconnect_reason = format!("gói tin phiên không hợp lệ: {err}");
                break;
            }
        };

        match packet {
            AgentPacket::Hello { .. } => {
                // Identity is fixed at handshake; a second Hello changes nothing.
            }
            AgentPacket::Heartbeat {
                active_app,
                window_title,
                cpu_pct,
                ram_pct,
                locked,
                running_apps,
            } => {
                last_heartbeat = Instant::now();
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(st) = guard.get_mut(&machine_id) {
                    if st.conn_id == conn_id {
                        st.active_app = clean_display_text(&active_app, 128);
                        st.window_title = clean_display_text(&window_title, 512);
                        st.cpu_pct = cpu_pct.min(100);
                        st.ram_pct = ram_pct.min(100);
                        st.locked = locked;
                        st.running_apps = running_apps
                            .iter()
                            .take(128)
                            .map(|a| clean_display_text(a, 128))
                            .filter(|a| !a.is_empty())
                            .collect();
                    }
                }
            }
            AgentPacket::ScreenThumb {
                format,
                image_bytes,
                ..
            } => {
                let fmt = clean_display_text(&format, 16).to_ascii_lowercase();
                let fmt = if fmt.is_empty() { "bmp".to_string() } else { fmt };
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(st) = guard.get_mut(&machine_id) {
                    if st.conn_id == conn_id {
                        st.latest_thumb = Some((fmt, image_bytes));
                        st.thumb_seq = st.thumb_seq.saturating_add(1);
                    }
                }
            }
            AgentPacket::FileCollected {
                request_id,
                relative_path,
                data,
            } => {
                if let Err(err) = handle_file_collected(
                    &shared,
                    &machine_id,
                    conn_id,
                    &room,
                    request_id,
                    &relative_path,
                    &data,
                ) {
                    // Đánh dấu phiên thu có lỗi lưu: chế độ kiểm tra tuyệt
                    // đối không xóa bài trên máy học sinh trong trường hợp này.
                    {
                        let mut guard =
                            shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(st) = guard.get_mut(&machine_id) {
                            if st.conn_id == conn_id {
                                if let Some(session) =
                                    st.collect_sessions.get_mut(&request_id)
                                {
                                    session.save_error = true;
                                }
                            }
                        }
                    }
                    let detail =
                        format!("Thu bài lỗi: tệp '{relative_path}' bị từ chối hoặc không lưu được: {err}");
                    push_classroom_log(&shared, room.generation, &machine_id, request_id, false, detail.clone());
                    let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(&shared, &room.name, &machine_id, &number, &name, "collect-error", detail);
                }
            }
            AgentPacket::ActionAck {
                request_id,
                ok,
                summary,
            } => {
                let summary = clean_display_text(&summary, 512);
                // A CollectFiles ack gets an enriched summary (file count,
                // bytes, destination folder; a clear warning on 0 files).
                let mut log_entry: Option<(bool, String)> = None;
                // Pha 2 chế độ kiểm tra: gói xóa chỉ được tạo khi quyết
                // định kiểm chứng đạt; gửi sau khi thả khóa stations.
                let mut pending_exam_delete: Option<TeacherPacket> = None;
                // Trong khóa stations chỉ ghi last_ack và lấy phiên thu
                // ra; kiểm chứng tệp đã lưu (I/O đĩa + SHA-256) chạy
                // ngoài khóa để không chặn mọi máy khác.
                let (collect_session, station_present) = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => {
                            st.last_ack = Some((request_id, ok, summary.clone()));
                            (st.collect_sessions.remove(&request_id), true)
                        }
                        _ => (None, false),
                    }
                };
                match collect_session {
                    Some(session) => {
                        let (log_ok, mut enriched) =
                            collect_ack_summary(ok, &summary, &session);
                        if session.exam {
                            match exam_delete_decision(ok, &summary, &session) {
                                Ok((relative_paths, checks)) => {
                                    enriched.push_str(&format!(
                                        "; chế độ kiểm tra: máy giáo viên đã kiểm chứng đủ {} tệp ({} bytes) đã lưu, đang xóa đúng các tệp đó trên máy học sinh",
                                        relative_paths.len(),
                                        session.total_bytes
                                    ));
                                    if agent_capabilities
                                        & AGENT_CAP_DELETE_COLLECTED_CHECKS
                                        == 0
                                    {
                                        enriched.push_str(
                                            " (máy học sinh dùng agent cũ chưa hỗ trợ kiểm chứng nội dung khi xóa: lệnh xóa gửi dạng cũ theo đường dẫn, nên cập nhật agent)",
                                        );
                                    }
                                    pending_exam_delete =
                                        Some(TeacherPacket::DeleteCollectedFiles {
                                            // Id riêng, truy vết được về
                                            // request thu gốc.
                                            request_id: request_id | (1u64 << 63),
                                            source_dir: "NopBai".to_string(),
                                            relative_paths,
                                            // Song song relative_paths:
                                            // (size, sha256_hex) dữ liệu đã
                                            // nhận/lưu ở pha thu. Agent cũ
                                            // không quảng bá khả năng này thì
                                            // bỏ checks để khung là dạng cũ
                                            // agent cũ decode được (xóa theo
                                            // đường dẫn như trước), thay vì
                                            // byte thừa ngắt phiên.
                                            checks: if agent_capabilities
                                                & AGENT_CAP_DELETE_COLLECTED_CHECKS
                                                != 0
                                            {
                                                checks
                                            } else {
                                                Vec::new()
                                            },
                                        });
                                }
                                Err(reason) => {
                                    enriched.push_str(&format!(
                                        "; chế độ kiểm tra: KHÔNG xóa bài trên máy học sinh vì {reason}"
                                    ));
                                }
                            }
                        }
                        {
                            let mut guard =
                                shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(st) = guard.get_mut(&machine_id) {
                                if st.conn_id == conn_id
                                    && st.room_generation == room.generation
                                {
                                    if let Some(dir) = &session.dir {
                                        st.collected_dir =
                                            dir.to_string_lossy().into_owned();
                                    }
                                    st.last_collect_summary = enriched.clone();
                                }
                            }
                        }
                        log_entry = Some((log_ok, enriched));
                    }
                    None if station_present => {
                        if let Some(count) = parse_collect_ack_count(&summary) {
                            // Ack without a registered session (e.g. the
                            // request predates this server run): still
                            // surface the 0-file warning clearly.
                            let (log_ok, enriched) = if ok && count == 0 {
                                (
                                    false,
                                    format!(
                                        "⚠ Thu được 0 tệp: thư mục nộp bài trống hoặc chưa có bài. ({summary})"
                                    ),
                                )
                            } else {
                                (ok, summary.clone())
                            };
                            {
                                let mut guard = shared
                                    .stations
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                if let Some(st) = guard.get_mut(&machine_id) {
                                    if st.conn_id == conn_id {
                                        st.last_collect_summary = enriched.clone();
                                    }
                                }
                            }
                            log_entry = Some((log_ok, enriched));
                        }
                    }
                    None => {}
                }
                match log_entry {
                    Some((log_ok, enriched)) => {
                        push_classroom_log(
                            &shared,
                            room.generation,
                            &machine_id,
                            request_id,
                            log_ok,
                            enriched.clone(),
                        );
                        let (number, name) =
                            station_log_identity(&shared, &room.name, &machine_id);
                        log_activity(
                            &shared,
                            &room.name,
                            &machine_id,
                            &number,
                            &name,
                            if log_ok { "collect" } else { "collect-error" },
                            enriched,
                        );
                    }
                    None => {
                        // Folder-send acks: intermediate files stay out
                        // of both logs (one folder = one log line per
                        // machine, from the final file); failures and
                        // the final ack are enriched with the folder
                        // name/total so the teacher sees the outcome.
                        let folder_info = {
                            let mut guard = shared
                                .folder_ack_info
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            guard.retain(|_, info| {
                                info.created.elapsed() < Duration::from_secs(3600)
                            });
                            guard.get(&request_id).cloned()
                        };
                        if let Some(info) = folder_info {
                            if ok && !info.is_final {
                                // last_ack above still records it.
                            } else {
                                let enriched = format!(
                                    "Gửi thư mục '{}' ({} tệp): {}",
                                    info.folder_name, info.total_files, summary
                                );
                                push_classroom_log(
                                    &shared,
                                    room.generation,
                                    &machine_id,
                                    request_id,
                                    ok,
                                    enriched.clone(),
                                );
                                let (number, name) =
                                    station_log_identity(&shared, &room.name, &machine_id);
                                log_activity(
                                    &shared,
                                    &room.name,
                                    &machine_id,
                                    &number,
                                    &name,
                                    if ok { "send-folder" } else { "ack-error" },
                                    enriched,
                                );
                            }
                        } else {
                            // Classroom + activity logs: only meaningful
                            // events. Routine screenshot/stream/remote-input
                            // acks stay out (last_ack above still records
                            // them); failures always get through.
                            if !ack_is_routine_noise(ok, &summary) {
                                push_classroom_log(
                                    &shared,
                                    room.generation,
                                    &machine_id,
                                    request_id,
                                    ok,
                                    summary.clone(),
                                );
                            }
                            if let Some((kind, detail)) = ack_activity(ok, &summary) {
                                let (number, name) =
                                    station_log_identity(&shared, &room.name, &machine_id);
                                log_activity(
                                    &shared, &room.name, &machine_id, &number, &name, kind,
                                    detail,
                                );
                            }
                        }
                    }
                }
                if let Some(delete_packet) = pending_exam_delete {
                    let delete_request_id = match &delete_packet {
                        TeacherPacket::DeleteCollectedFiles { request_id, .. } => *request_id,
                        _ => 0,
                    };
                    let file_count = match &delete_packet {
                        TeacherPacket::DeleteCollectedFiles {
                            relative_paths, ..
                        } => relative_paths.len(),
                        _ => 0,
                    };
                    match write_teacher_packet(&writer, &delete_packet) {
                        Ok(()) => {
                            let detail = format!(
                                "Chế độ kiểm tra: đã kiểm chứng bài thu và gửi lệnh xóa {file_count} tệp đã thu trong Desktop\\NopBai trên máy học sinh; chờ máy xác nhận đã xóa"
                            );
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                delete_request_id,
                                true,
                                detail.clone(),
                            );
                            let (number, name) =
                                station_log_identity(&shared, &room.name, &machine_id);
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &number,
                                &name,
                                "exam-delete-request",
                                detail,
                            );
                        }
                        Err(err) => {
                            let detail = format!(
                                "Chế độ kiểm tra: đã thu và kiểm chứng đủ bài nhưng không gửi được lệnh xóa bài trên máy học sinh: {err}; bài vẫn còn trong Desktop\\NopBai"
                            );
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                delete_request_id,
                                false,
                                detail.clone(),
                            );
                            let (number, name) =
                                station_log_identity(&shared, &room.name, &machine_id);
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &number,
                                &name,
                                "exam-delete-error",
                                detail,
                            );
                        }
                    }
                }
            }
            AgentPacket::UsbLockStatus { locked, error } => {
                let error = clean_display_text(&error, 512);
                let changed = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => {
                            let changed = st.usb_locked != locked
                                || st.usb_lock_error != error;
                            st.usb_locked = locked;
                            st.usb_lock_error = error.clone();
                            changed
                        }
                        _ => false,
                    }
                };
                if changed && (!error.is_empty() || locked) {
                    let detail = if error.is_empty() {
                        "USB lưu trữ đang khóa trên máy học sinh (agent đã kiểm chứng policy)".to_string()
                    } else if locked {
                        format!("USB lưu trữ đang khóa nhưng có cảnh báo: {error}")
                    } else {
                        format!("Khóa USB chưa đạt trên máy học sinh: {error}")
                    };
                    push_classroom_log(&shared, room.generation, &machine_id, 0, error.is_empty() || locked, detail.clone());
                    if !error.is_empty() {
                        let (number, name) =
                            station_log_identity(&shared, &room.name, &machine_id);
                        log_activity(
                            &shared,
                            &room.name,
                            &machine_id,
                            &number,
                            &name,
                            "usb-lock-error",
                            detail,
                        );
                    }
                }
            }
            AgentPacket::SafetyViolation {
                category_code,
                matched_rule,
                detail,
                auto_locked,
            } => {
                let student_name = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.violations_count += 1;
                            if auto_locked {
                                st.locked = true;
                            }
                            st.student_name.clone()
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    }
                };

                let event = SafetyViolationEvent {
                    timestamp_iso: utc_timestamp_iso(),
                    machine_id: machine_id.clone(),
                    student_name,
                    category: violation_category_from_code(category_code),
                    matched_rule: clean_display_text(&matched_rule, 256),
                    detail: clean_display_text(&detail, 1024),
                    auto_locked,
                    process_terminated: auto_locked,
                };
                // Dedupe: the same machine+category+rule within 60 s is
                // one meaningful log entry (count/lock state above still
                // update). Learning-app detections arrive warn-only
                // (auto_locked=false) from the agent and stay that way.
                let dedupe_key = format!(
                    "{}|{}|{}",
                    machine_id, category_code, event.matched_rule
                );
                let is_duplicate = {
                    let mut seen = shared
                        .violation_dedupe
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    // Chỉ chống trùng trong cùng room generation: khóa
                    // còn sót của phòng cũ (gói ghi dở lúc chuyển phòng)
                    // không chặn cảnh báo đầu tiên của phòng mới.
                    let dup = seen
                        .get(&dedupe_key)
                        .map(|(gen, t)| {
                            *gen == room.generation && t.elapsed() < Duration::from_secs(60)
                        })
                        .unwrap_or(false);
                    if !dup {
                        seen.insert(dedupe_key, (room.generation, Instant::now()));
                    }
                    dup
                };
                if !is_duplicate {
                    {
                        let mut vlist = shared
                            .recent_violations
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if vlist.len() >= MAX_RECENT_VIOLATIONS {
                            vlist.remove(0);
                        }
                        // Gắn generation của kết nối gửi gói: nếu giáo
                        // viên đã chuyển phòng trong lúc gói này đang
                        // xử lý, vi phạm của phòng cũ không hiện trong
                        // danh sách của phòng mới (recent_violations lọc
                        // theo generation đang phục vụ).
                        vlist.push((room.generation, event.clone()));
                    }
                    {
                        let _log_guard =
                            shared.log_mutex.lock().unwrap_or_else(|e| e.into_inner());
                        // Tách tệp theo ngày địa phương của máy giáo
                        // viên (violations_YYYY-MM-DD.csv), không gộp
                        // mọi ngày vào một tệp "live" lớn dần mãi.
                        let _ = violation_log::append_violation_csv(
                            &shared.data_dir.join("logs"),
                            &LocalDateTime::now_local().date,
                            &event,
                        );
                    }
                    let (number, _) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(
                        &shared,
                        &room.name,
                        &machine_id,
                        &number,
                        &event.student_name,
                        "violation",
                        format!(
                            "Vi phạm quy tắc: {} — quy tắc khớp '{}'. {}{}",
                            event.category.as_vi_label(),
                            event.matched_rule,
                            event.detail,
                            if event.auto_locked {
                                " (đã tự khóa máy)"
                            } else {
                                ""
                            }
                        ),
                    );
                }
            }
            AgentPacket::StudentCheckIn {
                student_name,
                class_name,
            } => {
                // Any StudentCheckIn answer ends the pending state, even
                // if the name itself turns out unusable.
                set_checkin_pending(&shared, &[machine_id.clone()], false);
                let (Some(student_name), Some(class_name)) = (
                    sanitize_limited_text(&student_name, 128),
                    sanitize_limited_text(&class_name, 128),
                ) else {
                    continue;
                };
                let checkin_display = if class_name.is_empty() {
                    student_name.clone()
                } else {
                    format!("{student_name} ({class_name})")
                };
                if !student_name.is_empty() {
                    display_name = checkin_display.clone();
                    let online_identity = {
                        let mut guard =
                            shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.get_mut(&machine_id) {
                            Some(st) if st.conn_id == conn_id => {
                                st.student_name = checkin_display.clone();
                                Some((st.machine_number.clone(), st.user_name.clone()))
                            }
                            _ => None,
                        }
                    };
                    let (machine_number, user_name) = online_identity.unwrap_or_else(|| {
                        (
                            machine_number_for(&shared, &room.name, &machine_id),
                            String::new(),
                        )
                    });
                    // Persist the attendance row (same machine+room+date
                    // updates in place) and the activity-log entry.
                    let now = LocalDateTime::now_local();
                    let saved = {
                        let _guard = shared
                            .records_mutex
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        shared.records.record_checkin(
                            &room.name,
                            &machine_id,
                            &machine_number,
                            &user_name,
                            &student_name,
                            &class_name,
                            &now,
                        )
                    };
                    match saved {
                        Ok(entry) => {
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                0,
                                true,
                                format!("Điểm danh: {checkin_display}"),
                            );
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &machine_number,
                                &checkin_display,
                                "checkin",
                                format!(
                                    "Điểm danh: {checkin_display}{}",
                                    if entry.period.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" — {}", entry.period)
                                    }
                                ),
                            );
                        }
                        Err(err) => {
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                0,
                                false,
                                format!(
                                    "Điểm danh: {checkin_display} (chưa lưu được danh sách điểm danh: {err})"
                                ),
                            );
                        }
                    }
                }
            }
            AgentPacket::StudentEvent { kind, text } => {
                let text = clean_display_text(&text, 500);
                let log_line = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => {
                            apply_student_event(st, kind, &text)
                        }
                        _ => None,
                    }
                };
                if let Some((log_ok, line, kind)) = log_line {
                    push_classroom_log(&shared, room.generation, &machine_id, 0, log_ok, line.clone());
                    let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(&shared, &room.name, &machine_id, &number, &name, kind, line);
                }
            }
        }
    }

    // Remove station only if this connection is still the active one.
    // Disconnect also ends any pending check-in for this station.
    let online_identity = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        let identity = match guard.get(&machine_id) {
            Some(st) if st.conn_id == conn_id => {
                Some((st.machine_number.clone(), st.student_name.clone()))
            }
            _ => None,
        };
        if let Some(st) = guard.get_mut(&machine_id) {
            if st.conn_id == conn_id {
                st.checkin_pending = false;
                guard.remove(&machine_id);
            }
        }
        identity
    };
    // Room switch already removed the station; fall back to the
    // persisted number and the last known display name. Đọc số máy đã
    // lưu ngoài khóa stations.
    let (disconnect_number, disconnect_name) = online_identity.unwrap_or_else(|| {
        (
            machine_number_for(&shared, &room.name, &machine_id),
            display_name.clone(),
        )
    });
    eprintln!("[QLPM-AI] Máy học sinh '{machine_id}' ({peer_addr}) đã ngắt kết nối: {disconnect_reason}.");
    record_connection_event_kind(&shared, &peer_addr, &machine_id, "disconnected",
        &format!("Máy đã ngắt kết nối: {disconnect_reason}."));
    log_activity(
        &shared,
        &room.name,
        &machine_id,
        &disconnect_number,
        &disconnect_name,
        "disconnected",
        format!("Máy đã ngắt kết nối: {disconnect_reason}."),
    );
    if let Ok(guard) = writer.lock() {
        let _ = guard.stream.shutdown(Shutdown::Both);
    };
}

/// Sanitize an untrusted `relative_path` from a student agent down to a safe single-segment basename.
/// Prevents any `..`, drive-letter, or directory traversal escape.
pub fn sanitize_basename(raw_path: &str) -> String {
    let candidate = raw_path
        .split(['/', '\\'])
        .rev()
        .find(|seg| {
            let trimmed = seg.trim();
            !trimmed.is_empty() && trimmed != "." && trimmed != ".."
        })
        .unwrap_or("");

    let cleaned = sanitize_component_chars(candidate);
    if !cleaned.chars().any(char::is_alphanumeric) {
        "collected_file.bin".to_string()
    } else {
        cleaned
    }
}

/// Sanitize a machine ID so it can safely be used as a single directory component under `BaiDaThu/`.
pub fn sanitize_machine_dir(machine_id: &str) -> String {
    let cleaned = sanitize_component_chars(machine_id);
    if !cleaned.chars().any(char::is_alphanumeric) {
        "unknown_station".to_string()
    } else {
        cleaned
    }
}

fn sanitize_component_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
        ) || ch.is_control()
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let mut no_traversal = out;
    while no_traversal.contains("..") {
        no_traversal = no_traversal.replace("..", "_");
    }
    let cleaned = no_traversal
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    // Tên thiết bị Windows (CON/NUL/COM1... kể cả có đuôi tệp) không
    // bao giờ được dùng nguyên văn làm thành phần đường dẫn: phòng,
    // máy hay tệp thu bài mang tên đó vẫn ghi được thành thư mục/tệp
    // thật nhờ tiền tố `_`.
    if is_windows_reserved_name(&cleaned) {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

/// Tên thư mục của một phòng dưới thư mục thu bài: một thành phần an
/// toàn (đã tránh tên thiết bị Windows), phòng không còn ký tự chữ/số
/// nào thì dùng tên dự phòng cố định.
fn room_dir_name(room_name: &str) -> String {
    let room = sanitize_component_chars(room_name.trim());
    if room.chars().any(char::is_alphanumeric) {
        room
    } else {
        "PhongTinHoc".to_string()
    }
}

/// Tệp sơ đồ riêng của một phòng: `layouts/<phòng>-<hash8>.json`.
/// Hậu tố hash của tên phòng gốc tránh hai phòng khác nhau nhưng sau
/// khi làm sạch lại trùng tên tệp (ví dụ `Phòng/1` và `Phòng_1`), và
/// tên phòng CON/NUL... vẫn thành tên tệp thường.
fn layout_path(data_dir: &std::path::Path, room_name: &str) -> PathBuf {
    let component: String = room_dir_name(room_name).chars().take(60).collect();
    let digest = sha256(room_name.trim().as_bytes());
    data_dir
        .join("layouts")
        .join(format!("{component}-{}.json", hex_encode(&digest[..4])))
}

/// Di chuyển sơ đồ chung cũ `room_layout.json` thành tệp riêng của
/// phòng đầu tiên mở/lưu sau nâng cấp. Đã có tệp riêng thì không đụng
/// gì; đổi tên thất bại thì sao chép rồi xóa tệp cũ. Gọi dưới
/// `layout_mutex`.
fn migrate_legacy_layout(data_dir: &std::path::Path, dest_path: &std::path::Path) {
    if dest_path.exists() {
        return;
    }
    let legacy = data_dir.join("room_layout.json");
    if !legacy.is_file() {
        return;
    }
    if let Some(parent) = dest_path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if fs::rename(&legacy, dest_path).is_err()
        && fs::copy(&legacy, dest_path).is_ok()
    {
        let _ = fs::remove_file(&legacy);
    }
}

/// Sanitize an untrusted collected `relative_path` into safe path
/// segments, preserving subdirectories (`Nhom1/BaiLam.docx`) while
/// dropping `.`/`..`/empty segments and Windows-reserved names, so the
/// result can never escape the session directory.
fn sanitize_relative_segments(relative_path: &str) -> Vec<String> {
    // Tên thiết bị Windows đã được `sanitize_component_chars` tiền tố
    // `_` cho từng thành phần.
    let mut segments: Vec<String> = relative_path
        .split(['/', '\\'])
        .map(|seg| seg.trim())
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .map(sanitize_component_chars)
        .filter(|seg| !seg.is_empty())
        .take(16)
        .collect();
    if segments.is_empty() || !segments.last().map(|s| s.chars().any(char::is_alphanumeric)).unwrap_or(false) {
        segments.push("collected_file.bin".to_string());
    }
    segments
}

/// `<collect_dir>/<room>/<YYYY-MM-DD>/<HHmmss>_<machine_id>` for one
/// collection session. `collect_root` đã là thư mục giáo viên chọn
/// (mặc định `server_data/BaiDaThu`) nên không lồng thêm `BaiDaThu`.
/// Room/machine are sanitized to single components.
fn collected_session_dir(
    collect_root: &std::path::Path,
    room_name: &str,
    machine_id: &str,
    date_ymd: &str,
    time_hms: &str,
) -> PathBuf {
    collect_root
        .join(room_dir_name(room_name))
        .join(date_ymd)
        .join(format!("{time_hms}_{}", sanitize_machine_dir(machine_id)))
}

fn save_collected_file_to(
    session_dir: &std::path::Path,
    relative_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let segments = sanitize_relative_segments(relative_path);
    let mut dest_path = session_dir.to_path_buf();
    for seg in &segments {
        dest_path.push(seg);
    }
    if !dest_path.starts_with(session_dir) {
        return Err("Đường dẫn tệp thu bài không hợp lệ".to_string());
    }
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("Không tạo được thư mục thu bài '{}': {e}", parent.display())
        })?;
    }
    fs::write(&dest_path, data)
        .map_err(|e| format!("Không ghi được tệp thu bài '{}': {e}", dest_path.display()))?;
    Ok(dest_path)
}

/// Save one FileCollected into its (station, request_id) session directory,
/// creating the directory on the first file, and update station/shared
/// collection state. All files of the same request share one directory.
///
/// Chỉ nhận tệp thuộc phiên thu giáo viên đã yêu cầu và đang chờ của
/// đúng máy/kết nối này: `request_id` lạ, phiên đã hết hạn, tổng dung
/// lượng phiên vượt 500 MB hoặc số tệp vượt trần đều bị từ chối trước
/// khi ghi đĩa (người gọi ghi nhật ký + báo giáo viên, và đánh dấu
/// phiên lỗi lưu để chế độ kiểm tra không xóa bài trên máy học sinh).
fn handle_file_collected(
    shared: &ServerShared,
    machine_id: &str,
    conn_id: u64,
    // Phòng của chính kết nối đã xác thực (không phải phòng đang phục
    // vụ lúc ghi xong): chuyển phòng giữa chừng không đổi thư mục lưu
    // bài của phòng cũ sang phòng mới, và latest_collected_dir gắn
    // generation này nên không ghi ngược vào phòng mới.
    room: &ActiveRoom,
    request_id: u64,
    relative_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let room_name = room.name.clone();
    // Lấy thư mục thu ngoài khóa stations (tránh khóa lồng nhau).
    let collect_dir_setting = shared
        .paths_settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .collect_dir
        .clone();
    let data_len = data.len() as u64;
    let session_dir = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard
            .get_mut(machine_id)
            .filter(|st| st.conn_id == conn_id)
            .ok_or_else(|| "Máy trạm không còn kết nối".to_string())?;
        // Không tự tạo phiên: chỉ phiên đã đăng ký khi giáo viên gửi
        // lệnh thu (send_collect / gửi trực tiếp CollectFiles) mới hợp lệ.
        let expired = match st.collect_sessions.get(&request_id) {
            None => {
                return Err(format!(
                    "tệp thu không thuộc yêu cầu thu bài nào đang chờ của máy này (request_id {request_id}); đã từ chối, không ghi đĩa"
                ));
            }
            Some(session) => session.created.elapsed() > MAX_COLLECT_SESSION_AGE,
        };
        if expired {
            st.collect_sessions.remove(&request_id);
            return Err(format!(
                "phiên thu bài (request_id {request_id}) đã quá hạn {} phút; đã từ chối tệp, giáo viên thu lại giúp em",
                MAX_COLLECT_SESSION_AGE.as_secs() / 60
            ));
        }
        let session = st
            .collect_sessions
            .get_mut(&request_id)
            .expect("phiên thu vừa kiểm tra tồn tại");
        if session.file_count >= MAX_COLLECT_FILES_PER_SESSION {
            return Err(format!(
                "phiên thu bài đã chạm trần {MAX_COLLECT_FILES_PER_SESSION} tệp; đã từ chối tệp '{relative_path}'"
            ));
        }
        if session.total_bytes.saturating_add(data_len) > MAX_COLLECT_BYTES {
            return Err(format!(
                "tổng dung lượng phiên thu bài vượt trần {} MB (đã nhận {} bytes, tệp '{relative_path}' thêm {data_len} bytes); đã từ chối tệp này",
                MAX_COLLECT_BYTES / (1024 * 1024),
                session.total_bytes
            ));
        }
        // Giữ chỗ dung lượng ngay trong khóa để tệp song song (nếu có)
        // không cùng vượt trần; ghi đĩa lỗi sẽ hoàn lại ở dưới.
        session.total_bytes += data_len;
        if session.dir.is_none() {
            let (date_ymd, time_hms) = local_date_time_strings();
            let root = collect_root(&collect_dir_setting, &shared.data_dir);
            session.dir = Some(collected_session_dir(
                &root,
                &room_name,
                machine_id,
                &date_ymd,
                &time_hms,
            ));
        }
        session.dir.clone().unwrap()
    };

    let saved_path = match save_collected_file_to(&session_dir, relative_path, data) {
        Ok(path) => path,
        Err(err) => {
            // Hoàn lại dung lượng đã giữ chỗ; người gọi đánh dấu
            // save_error cho phiên.
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(st) = guard.get_mut(machine_id) {
                if st.conn_id == conn_id {
                    if let Some(session) = st.collect_sessions.get_mut(&request_id) {
                        session.total_bytes = session.total_bytes.saturating_sub(data_len);
                    }
                }
            }
            return Err(err);
        }
    };
    let sha256_hex = hex_encode(&sha256(data));

    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get_mut(machine_id) {
            if st.conn_id == conn_id && st.room_generation == room.generation {
                if let Some(session) = st.collect_sessions.get_mut(&request_id) {
                    session.file_count += 1;
                    // total_bytes đã cộng lúc giữ chỗ, không cộng lại.
                    session.files.push(CollectedFileRecord {
                        relative_path: relative_path.to_string(),
                        saved_path: saved_path.clone(),
                        bytes: data_len,
                        sha256_hex,
                    });
                }
                st.collected_dir = session_dir.to_string_lossy().into_owned();
                if st.collected_files.len() < 1_000 {
                    st.collected_files
                        .push(saved_path.to_string_lossy().into_owned());
                }
            }
        }
    }
    {
        // Tệp của phòng cũ ghi xong muộn không ghi đè con trỏ thư mục
        // gần nhất của phòng mới (generation lớn hơn): đường đọc lọc
        // theo generation nên không lộ phòng cũ, nhưng ghi đè sẽ làm
        // mất con trỏ phòng mới và phải quét đĩa lại.
        let mut latest = shared
            .latest_collected_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if latest
            .as_ref()
            .map(|(gen, _)| room.generation >= *gen)
            .unwrap_or(true)
        {
            *latest = Some((room.generation, session_dir));
        }
    }
    Ok(saved_path)
}

/// Enriched CollectFiles ack summary from the server-side session stats.
/// Returns `(log_ok, summary)`; 0 files is a clear warning (log_ok=false)
/// even though the agent ack itself succeeded.
fn collect_ack_summary(ok: bool, agent_summary: &str, session: &CollectSession) -> (bool, String) {
    let dir_text = session
        .dir
        .as_ref()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !ok {
        if session.file_count > 0 {
            return (
                false,
                format!(
                    "Thu bài thất bại một phần: {agent_summary} (đã nhận {} tệp, {} bytes vào '{dir_text}')",
                    session.file_count, session.total_bytes
                ),
            );
        }
        return (false, format!("Thu bài thất bại: {agent_summary}"));
    }
    if session.file_count == 0 {
        return (
            false,
            format!(
                "⚠ Thu được 0 tệp: thư mục nộp bài trống hoặc chưa có bài. ({agent_summary})"
            ),
        );
    }
    (
        true,
        format!(
            "Đã thu {} tệp ({} bytes) vào '{dir_text}'",
            session.file_count, session.total_bytes
        ),
    )
}

/// Parse `Đã thu <n> tệp ...` agent summaries (fallback when no session
/// was registered for the ack's request_id).
fn parse_collect_ack_count(summary: &str) -> Option<usize> {
    parse_collect_ack_count_bytes(summary).map(|(count, _)| count)
}

/// Parse `Đã thu <n> tệp (<b> bytes) ...` agent summaries.
fn parse_collect_ack_count_bytes(summary: &str) -> Option<(usize, u64)> {
    let rest = summary.strip_prefix("Đã thu ")?;
    let (num, tail) = rest.split_once(' ')?;
    let tail = tail.strip_prefix("tệp (")?;
    let (bytes, _) = tail.split_once(" bytes)")?;
    Some((num.parse::<usize>().ok()?, bytes.parse::<u64>().ok()?))
}

/// Quyết định pha 2 chế độ kiểm tra: chỉ trả danh sách tệp được xóa
/// kèm `checks` song song `(size, sha256_hex)` của dữ liệu đã nhận khi
/// máy giáo viên đã nhận **và kiểm chứng** đủ bài (đọc lại tệp đã lưu,
/// khớp dung lượng và SHA-256). Mọi trường hợp còn lại (thu rỗng, ack
/// lỗi/thu một phần, lưu lỗi, số tệp/dung lượng lệch, tệp đã lưu
/// thiếu/sai nội dung, trùng đường dẫn) đều trả lý do và tuyệt đối
/// không xóa gì trên máy học sinh. Hàm làm I/O đĩa nên người gọi phải
/// chạy ngoài khóa `stations`.
fn exam_delete_decision(
    ack_ok: bool,
    ack_summary: &str,
    session: &CollectSession,
) -> Result<(Vec<String>, Vec<(u64, String)>), String> {
    if !session.source_dir.trim().eq_ignore_ascii_case("NopBai") {
        return Err(format!(
            "bài thu từ thư mục '{}' không phải Desktop\\NopBai",
            session.source_dir
        ));
    }
    if !ack_ok {
        return Err("máy học sinh báo thu bài lỗi hoặc thu thiếu một phần".to_string());
    }
    if ack_summary.contains("bị bỏ qua do vượt giới hạn") {
        return Err("một số tệp bị bỏ qua do vượt giới hạn dung lượng thu bài".to_string());
    }
    if session.file_count == 0 || session.files.is_empty() {
        return Err("thu được 0 tệp".to_string());
    }
    if session.save_error {
        return Err("có tệp không lưu được trên máy giáo viên".to_string());
    }
    let Some((ack_count, ack_bytes)) = parse_collect_ack_count_bytes(ack_summary) else {
        return Err("không đọc được số tệp/dung lượng trong xác nhận thu bài".to_string());
    };
    if ack_count != session.file_count
        || ack_count != session.files.len()
        || ack_bytes != session.total_bytes
    {
        return Err(format!(
            "số liệu không khớp (máy học sinh báo {ack_count} tệp/{ack_bytes} bytes, máy giáo viên đã lưu {} tệp/{} bytes)",
            session.file_count, session.total_bytes
        ));
    }
    let mut seen_relative: HashSet<&str> = HashSet::new();
    let mut seen_saved: HashSet<&PathBuf> = HashSet::new();
    for file in &session.files {
        if !seen_relative.insert(file.relative_path.as_str())
            || !seen_saved.insert(&file.saved_path)
        {
            return Err(format!(
                "đường dẫn tệp thu bị trùng ('{}') nên không chắc chắn đã lưu đủ từng tệp",
                file.relative_path
            ));
        }
        match fs::read(&file.saved_path) {
            Ok(saved) if saved.len() as u64 == file.bytes => {
                if hex_encode(&sha256(&saved)) != file.sha256_hex {
                    return Err(format!(
                        "tệp đã lưu '{}' trên máy giáo viên không khớp SHA-256 của dữ liệu đã nhận",
                        file.saved_path.display()
                    ));
                }
            }
            Ok(saved) => {
                return Err(format!(
                    "tệp đã lưu '{}' trên máy giáo viên có dung lượng {} bytes, không khớp {} bytes đã nhận",
                    file.saved_path.display(),
                    saved.len(),
                    file.bytes
                ));
            }
            Err(e) => {
                return Err(format!(
                    "không kiểm chứng được tệp đã lưu '{}' trên máy giáo viên: {e}",
                    file.saved_path.display()
                ));
            }
        }
    }
    Ok((
        session
            .files
            .iter()
            .map(|f| f.relative_path.clone())
            .collect(),
        session
            .files
            .iter()
            .map(|f| (f.bytes, f.sha256_hex.clone()))
            .collect(),
    ))
}

fn violation_category_from_code(code: u8) -> ViolationCategory {
    match code {
        1 => ViolationCategory::SensitiveAdultOrViolence,
        2 => ViolationCategory::GameEmulator,
        3 => ViolationCategory::BlockedGame,
        4 => ViolationCategory::CocCocBackgroundBypass,
        6 => ViolationCategory::TamperAttempt,
        _ => ViolationCategory::BlockedWebsite,
    }
}

fn utc_timestamp_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, m, d, hour, minute, second) = datetime_parts_from_unix(secs);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// (year, month, day, hour, minute, second) in UTC for a Unix timestamp.
fn datetime_parts_from_unix(secs: u64) -> (i64, u64, u64, u64, u64, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (UTC calendar date from days since 1970-01-01)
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

/// Local ("YYYY-MM-DD", "HHmmss") for collection folder names, so the
/// teacher finds today's homework under today's local date. Windows uses
/// GetLocalTime; other platforms (tests/dev) fall back to UTC.
fn local_date_time_strings() -> (String, String) {
    let now = LocalDateTime::now_local();
    (now.date, now.time.replace(':', ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::protocol::{read_frame, write_frame};
    use qlpm_common::wire::{encode_hello_with_capabilities, AGENT_CAPABILITIES_CURRENT};

    const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

    fn temp_data_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("qlpm_lan_server_{tag}_{nanos}"))
    }

    fn wait_until<F: Fn() -> bool>(timeout_ms: u64, cond: F) -> bool {
        // Floor of 5 s: on a loaded Windows CI runner (parallel tests,
        // Defender scanning fresh binaries/temp files) a 1 s deadline for
        // a localhost packet to be processed can expire spuriously. The
        // condition itself is unchanged; only the deadline grows.
        let steps = (timeout_ms.max(5_000) / 10).max(1);
        for _ in 0..steps {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    /// Perform the full challenge-response handshake as a current agent
    /// (advertises AGENT_CAPABILITIES_CURRENT in Hello).
    fn connect_agent(
        port: u16,
        secret: &str,
        machine_id: &str,
        student_name: &str,
    ) -> (TcpStream, SecureSession) {
        connect_agent_with_capabilities(
            port,
            secret,
            machine_id,
            student_name,
            AGENT_CAPABILITIES_CURRENT,
        )
    }

    /// Handshake with explicit Hello capabilities; 0 simulates an old
    /// agent that predates capability negotiation.
    fn connect_agent_with_capabilities(
        port: u16,
        secret: &str,
        machine_id: &str,
        student_name: &str,
        capabilities: u32,
    ) -> (TcpStream, SecureSession) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut stream).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        let hello = AgentPacket::Hello {
            machine_id: machine_id.into(),
            hostname: format!("PC-{machine_id}"),
            student_name: student_name.into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(secret, &agent_nonce, &server_nonce, machine_id),
        };
        if capabilities == 0 {
            hello.write_to(&mut stream).unwrap();
        } else {
            let frame = encode_hello_with_capabilities(&hello, capabilities).unwrap();
            write_frame(&mut stream, &frame).unwrap();
        }
        stream.flush().unwrap();
        match TeacherPacket::read_from(&mut stream).unwrap() {
            TeacherPacket::Welcome {
                accepted,
                server_nonce: welcome_nonce,
                proof,
                ..
            } => {
                assert!(accepted, "handshake must be accepted");
                assert_eq!(welcome_nonce, server_nonce);
                assert_eq!(
                    proof,
                    teacher_proof(secret, &agent_nonce, &server_nonce, machine_id)
                );
            }
            other => panic!("Expected Welcome, got {other:?}"),
        }
        let session = SecureSession::new(secret, &agent_nonce, &server_nonce, false);
        (stream, session)
    }

    fn send_agent(stream: &mut TcpStream, session: &mut SecureSession, packet: &AgentPacket) {
        let sealed = session.seal(&packet.encode());
        write_frame(stream, &sealed).unwrap();
        stream.flush().unwrap();
    }

    fn recv_teacher(stream: &mut TcpStream, session: &mut SecureSession) -> TeacherPacket {
        // Skip the automatic SetBubble pushed on (re)connect.
        loop {
            let frame = read_frame(stream).unwrap();
            let pt = session.open(&frame).unwrap();
            let packet = TeacherPacket::decode(&pt).unwrap();
            if !matches!(packet, TeacherPacket::SetBubble { .. }) {
                return packet;
            }
        }
    }

    #[test]
    fn handshake_failure_reasons_distinguish_timeout_closed_and_garbage() {
        let timeout = handshake_failure_reason("Quá hạn chờ khung dữ liệu/heartbeat");
        assert!(timeout.contains("handshake timeout"), "{timeout}");
        assert!(timeout.contains("10 giây"), "{timeout}");
        let closed = handshake_failure_reason("Kết nối đã đóng");
        assert!(closed.contains("trước khi gửi Hello"), "{closed}");
        assert_ne!(timeout, closed);
        assert!(handshake_failure_reason("Từ chối khung quá lớn: 99999999 bytes")
            .contains("quá lớn"));
        assert!(handshake_failure_reason("Lỗi đọc TCP: reset").contains("reset"));
    }

    #[test]
    fn start_rejects_weak_or_default_secret() {
        let dir = temp_data_dir("weaksecret");
        assert!(TeacherServer::start("127.0.0.1", 0, 0, "phongmay".into(), dir.clone()).is_err());
        assert!(TeacherServer::start("127.0.0.1", 0, 0, "short".into(), dir.clone()).is_err());
        assert!(
            TeacherServer::start("127.0.0.1", 0, 0, "12345678901234567890123".into(), dir.clone())
                .is_err()
        );
    }

    #[test]
    fn handshake_wrong_proof_invalid_id_duplicate_and_encrypted_command() {
        let dir = temp_data_dir("handshake");
        let server =
            TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();
        assert!(port > 0);

        // 1. Wrong proof -> disconnected, no Welcome, not registered.
        let mut bad = TcpStream::connect(("127.0.0.1", port)).unwrap();
        bad.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut bad).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "PC-01".into(),
            student_name: "Nguyễn Văn A".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof("wrong-secret-0123456789abcdef00", &agent_nonce, &server_nonce, "MAY01"),
        }
        .write_to(&mut bad)
        .unwrap();
        bad.flush().unwrap();
        assert!(
            TeacherPacket::read_from(&mut bad).is_err(),
            "wrong proof must be disconnected without Welcome"
        );
        assert!(server.connected_stations().is_empty());

        // 2. Invalid machine_id (XSS payload) with a correct proof -> rejected.
        let mut xss = TcpStream::connect(("127.0.0.1", port)).unwrap();
        xss.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut xss).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        let evil_id = "x');alert(1);//";
        AgentPacket::Hello {
            machine_id: evil_id.into(),
            hostname: "PC-X".into(),
            student_name: "Evil".into(),
            mac_address: "AA:BB:CC:DD:EE:99".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, evil_id),
        }
        .write_to(&mut xss)
        .unwrap();
        xss.flush().unwrap();
        assert!(TeacherPacket::read_from(&mut xss).is_err());
        assert!(server.connected_stations().is_empty());

        // 3. Correct handshake registers the station.
        let (mut good, mut good_session) = connect_agent(port, TEST_SECRET, "MAY02", "Trần Thị B");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        assert_eq!(server.connected_stations()[0].machine_id, "MAY02");
        assert_eq!(server.connected_stations()[0].student_name, "Trần Thị B");

        // 4. Duplicate machine_id is rejected; the original stays online.
        let mut dup = TcpStream::connect(("127.0.0.1", port)).unwrap();
        dup.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut dup).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        AgentPacket::Hello {
            machine_id: "MAY02".into(),
            hostname: "PC-FAKE".into(),
            student_name: "Giả mạo".into(),
            mac_address: "AA:BB:CC:DD:EE:02".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY02"),
        }
        .write_to(&mut dup)
        .unwrap();
        dup.flush().unwrap();
        match TeacherPacket::read_from(&mut dup).unwrap() {
            TeacherPacket::Welcome { accepted, proof, .. } => {
                assert!(!accepted, "duplicate must be rejected");
                assert_eq!(
                    proof,
                    teacher_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY02")
                );
            }
            other => panic!("Expected Welcome(false), got {other:?}"),
        }
        assert_eq!(server.connected_stations().len(), 1);
        assert_eq!(server.connected_stations()[0].student_name, "Trần Thị B");

        // 4b. Every attempt above is in connection_events with a distinct,
        // teacher-readable reason (wrong room code vs invalid machine_id
        // vs duplicate vs accepted) instead of a silently empty grid.
        let events = server.connection_events();
        let reasons: Vec<(&str, bool, &str)> = events
            .iter()
            .map(|e| (e.machine_id.as_str(), e.accepted, e.reason.as_str()))
            .collect();
        assert!(
            reasons.iter().any(|(id, ok, r)| *id == "MAY01" && !ok && r.contains("Sai mã phòng")),
            "wrong-proof event missing: {reasons:?}"
        );
        assert!(
            reasons.iter().any(|(_, ok, r)| !ok && r.contains("không hợp lệ")),
            "invalid machine_id event missing: {reasons:?}"
        );
        assert!(
            reasons.iter().any(|(id, ok, r)| *id == "MAY02" && *ok && r.contains("thành công")),
            "accepted event missing: {reasons:?}"
        );
        assert!(
            reasons.iter().any(|(id, ok, r)| *id == "MAY02" && !ok && r.contains("Trùng mã máy")),
            "duplicate event missing: {reasons:?}"
        );

        // 4c. A peer that connects TCP then vanishes before Hello is also
        // recorded (previously a silent return).
        {
            let mut ghost = TcpStream::connect(("127.0.0.1", port)).unwrap();
            ghost.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            // Read the Challenge so the server is parked waiting for Hello,
            // then vanish: deterministic closed-before-Hello path.
            let _ = TeacherPacket::read_from(&mut ghost).unwrap();
            drop(ghost);
        }
        assert!(
            wait_until(2000, || server
                .connection_events()
                .iter()
                .any(|e| !e.accepted && e.reason.contains("trước khi gửi Hello"))),
            "closed-before-Hello event missing: {:?}",
            server.connection_events()
        );

        // 5. Commands arrive encrypted and decrypt with the agent session.
        let cmd = TeacherPacket::SetScreenLock {
            request_id: 77,
            locked: true,
            message: "Chú ý nghe giảng".into(),
        };
        server.send_to_station("MAY02", &cmd).unwrap();
        assert_eq!(recv_teacher(&mut good, &mut good_session), cmd);

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_heartbeat_thumb_file_violation_and_replay_rejection() {
        let dir = temp_data_dir("fullflow");
        let server =
            TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY04", "Phạm Gia Huy");

        send_agent(
            &mut client,
            &mut session,
            &AgentPacket::Heartbeat {
                active_app: "WINWORD.EXE".into(),
                window_title: "BaiTapTin7.docx - Word".into(),
                cpu_pct: 37,
                ram_pct: 64,
                locked: false,
                running_apps: vec!["WINWORD.EXE".into(), "chrome.exe".into()],
            },
        );
        let bmp_bytes = vec![0x42, 0x4D, 0x36, 0x00, 0x00, 0x00, 0xAB, 0xCD];
        send_agent(
            &mut client,
            &mut session,
            &AgentPacket::ScreenThumb {
                width: 160,
                height: 90,
                format: "bmp".into(),
                image_bytes: bmp_bytes.clone(),
            },
        );
        // Giáo viên yêu cầu thu trước; tệp không thuộc yêu cầu đang chờ
        // sẽ bị từ chối (xem test riêng).
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        server
            .send_collect(
                Some(&["MAY04".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 10,
                    source_dir: "NopBai".into(),
                    max_bytes: 1_000_000,
                },
                false,
            )
            .unwrap();
        let file_payload = b"PK\x03\x04REAL_STUDENT_DOCX_DATA".to_vec();
        send_agent(
            &mut client,
            &mut session,
            &AgentPacket::FileCollected {
                request_id: 10,
                relative_path: "../../etc/../../BaiLam_Huy.docx".into(),
                data: file_payload.clone(),
            },
        );
        send_agent(
            &mut client,
            &mut session,
            &AgentPacket::ActionAck {
                request_id: 10,
                ok: true,
                summary: "Đã gửi 1 tệp bài làm".into(),
            },
        );
        send_agent(
            &mut client,
            &mut session,
            &AgentPacket::SafetyViolation {
                category_code: 3,
                matched_rule: "robloxplayerbeta.exe".into(),
                detail: "Phát hiện Roblox -> Tự đóng và khóa máy".into(),
                auto_locked: true,
            },
        );

        assert!(wait_until(1500, || {
            server
                .connected_stations()
                .first()
                .is_some_and(|s| s.violations_count == 1 && !s.collected_files.is_empty() && s.has_thumb)
        }));
        let snap = &server.connected_stations()[0];
        assert_eq!(snap.active_app, "WINWORD.EXE");
        assert_eq!(snap.cpu_pct, 37);
        assert!(snap.locked);
        assert_eq!(server.latest_thumb("MAY04"), Some(bmp_bytes));
        assert_eq!(snap.last_ack, Some((10, true, "Đã gửi 1 tệp bài làm".to_string())));

        // Collected into BaiDaThu/<room>/<YYYY-MM-DD>/<HHmmss>_MAY04/ with
        // the traversal in relative_path stripped to the basename.
        assert!(
            snap.collected_dir.contains("BaiDaThu"),
            "collected_dir: {}",
            snap.collected_dir
        );
        assert!(snap.collected_dir.ends_with("_MAY04"), "{}", snap.collected_dir);
        assert!(
            snap.last_collect_summary.contains("Đã thu 1 tệp"),
            "{}",
            snap.last_collect_summary
        );
        let expected_file = PathBuf::from(&snap.collected_dir)
            .join("etc")
            .join("BaiLam_Huy.docx");
        assert!(expected_file.exists(), "{}", expected_file.display());
        assert_eq!(fs::read(&expected_file).unwrap(), file_payload);
        assert_eq!(
            server.collected_open_target(),
            PathBuf::from(&snap.collected_dir)
        );
        // Nhật ký vi phạm tách theo ngày, không còn tệp gộp "live".
        let log_names: Vec<String> = fs::read_dir(dir.join("logs"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            log_names
                .iter()
                .any(|n| n.starts_with("violations_2") && n.ends_with(".csv")),
            "{log_names:?}"
        );
        assert!(!log_names.iter().any(|n| n == "violations_live.csv"));

        // Replay: re-sending an already-used sealed frame disconnects the station.
        let heartbeat = AgentPacket::Heartbeat {
            active_app: "WINWORD.EXE".into(),
            window_title: "x".into(),
            cpu_pct: 1,
            ram_pct: 1,
            locked: false,
            running_apps: vec![],
        };
        let sealed = session.seal(&heartbeat.encode());
        write_frame(&mut client, &sealed).unwrap();
        client.flush().unwrap();
        thread::sleep(Duration::from_millis(100));
        write_frame(&mut client, &sealed).unwrap();
        client.flush().unwrap();
        assert!(
            wait_until(2000, || server.connected_stations().is_empty()),
            "replayed frame must disconnect the station"
        );

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn traversal_sanitization_and_multi_client_broadcast() {
        assert_eq!(sanitize_basename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_basename(r"..\..\Windows\System32\cmd.exe"), "cmd.exe");
        assert_eq!(sanitize_basename("../../.."), "collected_file.bin");
        assert_eq!(sanitize_basename(""), "collected_file.bin");
        assert_eq!(sanitize_machine_dir("../MAY:01/..\\bad"), "__MAY_01___bad");
        assert_eq!(sanitize_machine_dir(".."), "unknown_station");
        // Tên thiết bị Windows không bao giờ thành thư mục/tệp nguyên văn.
        assert_eq!(sanitize_basename("CON.docx"), "_CON.docx");
        assert_eq!(sanitize_machine_dir("NUL"), "_NUL");
        assert_eq!(room_dir_name("COM1"), "_COM1");
        assert_eq!(room_dir_name("Phòng Tin 1"), "Phòng Tin 1");

        let dir = temp_data_dir("broadcast");
        let server =
            TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();

        let (mut c1, mut s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
        let (mut c2, mut s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS MAY02");
        assert!(wait_until(1000, || server.connected_stations().len() == 2));

        let pkt = TeacherPacket::CloseAllStudentApps {
            request_id: 55,
            extra_preserve: vec![],
            force: true,
        };
        assert_eq!(server.send_to_all(&pkt).unwrap(), 2);
        assert_eq!(recv_teacher(&mut c1, &mut s1), pkt);
        assert_eq!(recv_teacher(&mut c2, &mut s2), pkt);

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn switch_room_disconnects_old_stations_and_authenticates_new_room_only() {
        const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
        let dir = temp_data_dir("switchroom");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(),
            "Phòng Tin học 1".into(), dir.clone(),
        ).unwrap();
        let port = server.bound_tcp_port();
        let (mut old_client, _old_session) =
            connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));

        // Student scan payloads (probe reply + periodic announcement)
        // name the active room, and the signed beacon verifies only
        // with the active room's key.
        let scan_payloads = |server: &TeacherServerHandle| {
            (
                announcement_payload(&server.shared),
                signed_beacon_payload(&server.shared),
            )
        };
        let (announce, beacon) = scan_payloads(&server);
        assert_eq!(
            qlpm_common::discovery::decode_room_announcement(&announce).unwrap().room_name,
            "Phòng Tin học 1"
        );
        assert!(TeacherBeacon::decode_and_verify(&beacon, TEST_SECRET).is_some());
        assert!(TeacherBeacon::decode_and_verify(&beacon, KEY2).is_none());

        // Switch without restart: old station disconnected + grid cleared.
        let disconnected = server.switch_room("Phòng Tin học 2", KEY2).unwrap();
        assert_eq!(disconnected, 1);
        assert_eq!(server.room_name(), "Phòng Tin học 2");
        assert!(server.connected_stations().is_empty());
        old_client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        // Drain any queued frame (auto SetBubble), then the socket must
        // reach EOF/error: the switch closed it.
        let mut closed = false;
        let mut buf = [0u8; 4096];
        for _ in 0..10 {
            match old_client.read(&mut buf) {
                Ok(0) | Err(_) => {
                    closed = true;
                    break;
                }
                Ok(_) => continue,
            }
        }
        assert!(closed, "old-room station socket must be closed by the switch");
        assert!(server.connection_events().iter().any(|e| e.kind == "room-switch"));

        // Scan now sees only the new room; beacon verifies with new key.
        let (announce, beacon) = scan_payloads(&server);
        assert_eq!(
            qlpm_common::discovery::decode_room_announcement(&announce).unwrap().room_name,
            "Phòng Tin học 2"
        );
        assert!(TeacherBeacon::decode_and_verify(&beacon, KEY2).is_some());
        assert!(TeacherBeacon::decode_and_verify(&beacon, TEST_SECRET).is_none());

        // Old-room student (old name+code => old key) is rejected...
        let mut stale = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stale.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut stale).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "PC-MAY01".into(),
            student_name: "HS Phòng 1".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
        }.write_to(&mut stale).unwrap();
        stale.flush().unwrap();
        assert!(TeacherPacket::read_from(&mut stale).is_err());
        assert!(server.connected_stations().is_empty());

        // ...while the same machine with the new room's key connects.
        let (_new_client, _new_session) = connect_agent(port, KEY2, "MAY01", "HS Phòng 2");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        assert_eq!(server.connected_stations()[0].student_name, "HS Phòng 2");

        // Switching to the room already served is a no-op (no disconnect).
        assert_eq!(server.switch_room("Phòng Tin học 2", KEY2).unwrap(), 0);
        assert_eq!(server.connected_stations().len(), 1);
        assert!(server.switch_room("Phòng X", "short").is_err());
        assert_eq!(server.room_name(), "Phòng Tin học 2");

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn routine_ack_noise_filter_keeps_errors_and_important_events() {
        // Screenshot/stream/remote-input successes are log noise...
        assert!(ack_is_routine_noise(true, "Đã chụp và gửi ảnh màn hình 320x180 JPEG (1234 bytes)"));
        assert!(ack_is_routine_noise(true, "Đã chuyển chế độ ảnh sang HD 1280x720 (q=72, 700ms, 999 bytes)"));
        assert!(ack_is_routine_noise(true, "RequestThumb ok"));
        assert!(ack_is_routine_noise(true, "SetStreamMode ok"));
        assert!(ack_is_routine_noise(true, "RemoteInput: di chuyển chuột"));
        // ...but failures and important commands always reach the log.
        assert!(!ack_is_routine_noise(false, "Đã chụp và gửi ảnh màn hình thất bại"));
        assert!(!ack_is_routine_noise(false, "SetStreamMode lỗi"));
        assert!(!ack_is_routine_noise(true, "Đã khóa màn hình"));
        assert!(!ack_is_routine_noise(true, "Đã thu 3 tệp (100 bytes) từ 'NopBai'"));
        assert!(!ack_is_routine_noise(true, "Đã mở khóa khẩn cấp tại chỗ bằng mật khẩu giáo viên"));
        assert!(!ack_is_routine_noise(true, "Điểm danh: Nguyễn Văn A (7A9)"));
    }

    #[test]
    fn attendance_and_activity_log_persist_filter_noise_and_allow_name_fix() {
        let dir = temp_data_dir("records");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();
        let today = LocalDateTime::now_local().date;
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS07");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        server.assign_machine_number("MAY01", "07").unwrap();

        // Student checks in with a mistyped name.
        send_agent(&mut client, &mut session, &AgentPacket::StudentCheckIn {
            student_name: "Nguyen Van A".into(),
            class_name: "7A9".into(),
        });
        assert!(wait_until(1000, || {
            server.attendance_entries(&today).map(|v| v.len() == 1).unwrap_or(false)
        }));
        let entry = server.attendance_entries(&today).unwrap()[0].clone();
        assert_eq!(entry.room, "Phòng Tin 1");
        assert_eq!(entry.machine_number, "07");
        assert_eq!(entry.user_name, "HS07");
        assert_eq!(entry.student_name, "Nguyen Van A");
        assert!(dir.join("DiemDanh").join("Phòng Tin 1").join(format!("{today}.tsv")).exists());

        // Hand raise/lower, a routine screenshot ack (noise), a violation,
        // teacher lock + chat open: only meaningful events are logged.
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND, text: String::new(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_CLEAR, text: String::new(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 41, ok: true,
            summary: "Đã chụp và gửi ảnh màn hình 320x180 JPEG (1234 bytes)".into(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::SafetyViolation {
            category_code: 5,
            matched_rule: "tiktok.com".into(),
            detail: "Mở trang bị cấm".into(),
            auto_locked: false,
        });
        server.send_to_station("MAY01", &TeacherPacket::SetScreenLock {
            request_id: 42, locked: true, message: "Khóa màn hình".into(),
        }).unwrap();
        server.send_bubble(Some(&["MAY01".to_string()]), 43, true, false, None, true).unwrap();
        server.send_to_station("MAY01", &TeacherPacket::RequestThumb { request_id: 44 }).unwrap();
        server.send_to_station("MAY01", &TeacherPacket::SetStreamMode {
            request_id: 45, hd: true, width: 1280, height: 720, interval_ms: 700, quality: 72,
        }).unwrap();

        let kinds = |server: &TeacherServerHandle| -> Vec<String> {
            server.activity_entries(&today).unwrap().iter().map(|e| e.kind.clone()).collect()
        };
        assert!(wait_until(1000, || {
            let logged = kinds(&server);
            ["connected", "checkin", "hand-raise", "hand-lower", "violation", "lock", "chat-open"]
                .iter()
                .all(|expected| logged.iter().any(|k| k == expected))
        }));
        let logged = kinds(&server);
        for expected in ["connected", "checkin", "hand-raise", "hand-lower", "violation", "lock", "chat-open"] {
            assert!(logged.iter().any(|k| k == expected), "missing {expected} in {logged:?}");
        }
        let details: Vec<String> = server.activity_entries(&today).unwrap()
            .iter().map(|e| e.detail.clone()).collect();
        assert!(
            !details.iter().any(|d| d.contains("chụp và gửi ảnh") || d.contains("RequestThumb")),
            "routine screenshot/stream noise must not be logged: {details:?}"
        );
        assert!(!details.iter().any(|d| d.contains(TEST_SECRET)), "room secret must never be logged");

        // Teacher fixes the name: saved row + online station display update.
        let fixed = server
            .update_attendance(&entry.id, Some("Nguyễn Văn An"), Some("7A10"))
            .unwrap();
        assert_eq!(fixed.id, entry.id);
        assert_eq!(server.connected_stations()[0].student_name, "Nguyễn Văn An (7A10)");
        assert_eq!(server.attendance_entries(&today).unwrap()[0].student_name, "Nguyễn Văn An");
        assert!(kinds(&server).iter().any(|k| k == "attendance-updated"));

        // Disconnect is logged too, and everything survives on disk.
        drop(client);
        assert!(wait_until(1000, || kinds(&server).contains(&"disconnected".to_string())));
        assert!(dir.join("NhatKyHoatDong").join("Phòng Tin 1").join(format!("{today}.tsv")).exists());
        let csv = server.attendance_csv(&today).unwrap();
        assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(String::from_utf8_lossy(&csv).contains("Nguyễn Văn An"));

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collected_paths_sanitize_and_group_by_session() {
        assert_eq!(
            sanitize_relative_segments("Nhom1/BaiLam.docx"),
            vec!["Nhom1".to_string(), "BaiLam.docx".to_string()]
        );
        assert_eq!(
            sanitize_relative_segments("../../etc/passwd"),
            vec!["etc".to_string(), "passwd".to_string()]
        );
        assert_eq!(
            sanitize_relative_segments(r"C:\Windows\..\Bai.docx"),
            vec!["C_".to_string(), "Windows".to_string(), "Bai.docx".to_string()]
        );
        assert_eq!(sanitize_relative_segments(""), vec!["collected_file.bin".to_string()]);
        assert_eq!(sanitize_relative_segments("CON.docx"), vec!["_CON.docx".to_string()]);

        // collect_root đã gồm BaiDaThu (mặc định) hoặc là thư mục giáo
        // viên chọn: phiên thu nằm thẳng dưới gốc, không lồng BaiDaThu.
        let base = temp_data_dir("collectpath").join("BaiDaThu");
        let session = collected_session_dir(&base, "Phòng Tin/1", "MAY01", "2026-12-26", "093015");
        assert_eq!(
            session,
            base.join("Phòng Tin_1")
                .join("2026-12-26")
                .join("093015_MAY01")
        );
        let saved = save_collected_file_to(&session, "../Nhom2/Bai.docx", b"data").unwrap();
        assert_eq!(saved, session.join("Nhom2").join("Bai.docx"));
        assert_eq!(fs::read(&saved).unwrap(), b"data");
        let _ = fs::remove_dir_all(&base);

        // 0-file and failure summaries.
        let empty = CollectSession::new(true, "NopBai".to_string());
        let (ok, summary) = collect_ack_summary(true, "Đã thu 0 tệp (0 bytes) từ 'NopBai'", &empty);
        assert!(!ok && summary.contains("⚠") && summary.contains("0 tệp"), "{summary}");
        let (ok, summary) = collect_ack_summary(false, "Không tìm thấy thư mục", &empty);
        assert!(!ok && summary.contains("thất bại"), "{summary}");
        assert_eq!(parse_collect_ack_count("Đã thu 12 tệp (3 bytes) từ 'NopBai'"), Some(12));
        assert_eq!(parse_collect_ack_count("Đã khóa màn hình"), None);
    }

    #[test]
    fn student_event_checkin_pending_log_filter_and_collect_grouping() {
        let dir = temp_data_dir("classroom");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        let snap = |server: &TeacherServerHandle| server.connected_stations()[0].clone();

        // Check-in: pending on send, cleared by StudentCheckIn.
        server
            .send_to_station("MAY01", &TeacherPacket::RequestCheckIn { request_id: 1, prompt: "Tên?".into() })
            .unwrap();
        assert!(snap(&server).checkin_pending);
        assert!(matches!(recv_teacher(&mut client, &mut session), TeacherPacket::RequestCheckIn { .. }));
        send_agent(&mut client, &mut session, &AgentPacket::StudentCheckIn {
            student_name: "Nguyễn Văn A".into(),
            class_name: "7A9".into(),
        });
        assert!(wait_until(1000, || !snap(&server).checkin_pending
            && snap(&server).student_name.contains("Nguyễn Văn A")));
        // Check-in must not lose the Windows user name from Hello.
        assert_eq!(snap(&server).user_name, "HS MAY01");
        assert!(wait_until(1000, || server.recent_acks().iter().any(|(_, _, ok, s)| *ok && s.contains("Điểm danh"))));

        // Check-in again, then cancel: pending cleared on cancel send.
        server
            .send_to_station("MAY01", &TeacherPacket::RequestCheckIn { request_id: 2, prompt: "Tên?".into() })
            .unwrap();
        assert!(snap(&server).checkin_pending);
        server
            .send_to_station("MAY01", &TeacherPacket::CancelCheckIn { request_id: 3 })
            .unwrap();
        assert!(!snap(&server).checkin_pending);
        let _ = recv_teacher(&mut client, &mut session);
        assert!(matches!(recv_teacher(&mut client, &mut session), TeacherPacket::CancelCheckIn { .. }));

        // Chat defaults off: message dropped with a light warning, but
        // hand-raise is always accepted (attached text ignored).
        assert!(!snap(&server).chat_enabled && snap(&server).bubble_enabled);
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_MESSAGE,
            text: "Tin nhan khi chat tat".into(),
        });
        assert!(wait_until(1000, || server
            .recent_acks()
            .iter()
            .any(|(_, _, ok, text)| !ok && text.contains("giao tiếp đang tắt"))));
        assert!(snap(&server).student_message.is_empty());
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND,
            text: "text khi chat tat".into(),
        });
        assert!(wait_until(1000, || snap(&server).hand));
        assert!(snap(&server).student_message.is_empty());
        // Teacher enables chat, then clears the hand via hand-clear.
        server.send_bubble(Some(&["MAY01".to_string()]), 50, true, false, None, true).unwrap();
        assert!(snap(&server).chat_enabled);
        server.clear_hand_and_notify(Some(&["MAY01".to_string()]), 51).unwrap();
        assert!(!snap(&server).hand);
        // Drain bubble + confirmation packets (recv_teacher skips bubble).
        assert!(matches!(recv_teacher(&mut client, &mut session), TeacherPacket::ShowMessage { .. }));

        // StudentEvent: hand/help/done/message state + log, then clear.
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND,
            text: "Em chưa hiểu bài 3".into(),
        });
        assert!(wait_until(1000, || {
            let s = snap(&server);
            s.hand && s.student_message == "Em chưa hiểu bài 3" && !s.student_event_at.is_empty()
        }));
        assert!(server.recent_acks().iter().any(|(_, _, _, s)| s.contains("Giơ tay")));
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent { kind: STUDENT_EVENT_NEED_HELP, text: String::new() });
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent { kind: STUDENT_EVENT_DONE, text: String::new() });
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_MESSAGE,
            text: "Em nộp bài rồi ạ".into(),
        });
        assert!(wait_until(1000, || {
            let s = snap(&server);
            s.help && s.done && s.student_message == "Em nộp bài rồi ạ"
        }));
        send_agent(&mut client, &mut session, &AgentPacket::StudentEvent { kind: STUDENT_EVENT_CLEAR, text: String::new() });
        assert!(wait_until(1000, || {
            let s = snap(&server);
            !s.hand && !s.help && !s.done && s.student_message.is_empty()
        }));

        // Routine thumb ack: last_ack updates, classroom log does not.
        let log_len = server.recent_acks().len();
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 0,
            ok: true,
            summary: "Đã chụp và gửi ảnh màn hình 320x180 JPEG (100 bytes)".into(),
        });
        assert!(wait_until(1000, || snap(&server).last_ack.as_ref().map(|a| a.0) == Some(0)));
        assert_eq!(server.recent_acks().len(), log_len, "thumb ack must not enter the log");
        // The same summary as a failure does enter the log.
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 9,
            ok: false,
            summary: "Chụp ảnh màn hình thất bại".into(),
        });
        assert!(wait_until(1000, || server.recent_acks().len() == log_len + 1));

        // Collect: two files of one request share one session directory.
        server
            .send_to_station("MAY01", &TeacherPacket::CollectFiles {
                request_id: 42,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            })
            .unwrap();
        let _ = recv_teacher(&mut client, &mut session);
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 42,
            relative_path: "Nhom1/Bai1.docx".into(),
            data: b"abc".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 42,
            relative_path: "../../Bai2.docx".into(),
            data: b"de".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 42,
            ok: true,
            summary: "Đã thu 2 tệp (5 bytes) từ 'NopBai'".into(),
        });
        assert!(wait_until(1500, || snap(&server).last_collect_summary.contains("Đã thu 2 tệp")));
        let s = snap(&server);
        assert!(s.collected_dir.contains("BaiDaThu"), "{}", s.collected_dir);
        assert!(s.collected_dir.contains("Phòng Tin 1"), "{}", s.collected_dir);
        assert!(s.collected_dir.ends_with("_MAY01"), "{}", s.collected_dir);
        assert!(s.last_collect_summary.contains("5 bytes"), "{}", s.last_collect_summary);
        assert!(s.last_collect_summary.contains(&s.collected_dir), "{}", s.last_collect_summary);
        assert!(PathBuf::from(&s.collected_dir).join("Nhom1").join("Bai1.docx").exists());
        assert!(PathBuf::from(&s.collected_dir).join("Bai2.docx").exists());
        assert_eq!(server.collected_open_target(), PathBuf::from(&s.collected_dir));

        // Collect with 0 files: clear warning, previous dir kept.
        server
            .send_to_station("MAY01", &TeacherPacket::CollectFiles {
                request_id: 43,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            })
            .unwrap();
        let _ = recv_teacher(&mut client, &mut session);
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 43,
            ok: true,
            summary: "Đã thu 0 tệp (0 bytes) từ 'NopBai'".into(),
        });
        assert!(wait_until(1000, || snap(&server).last_collect_summary.contains("0 tệp")));
        let s2 = snap(&server);
        assert!(s2.last_collect_summary.contains("⚠"), "{}", s2.last_collect_summary);
        assert_eq!(s2.collected_dir, s.collected_dir);
        assert!(server
            .recent_acks()
            .iter()
            .any(|(_, id, ok, text)| *id == 43 && !ok && text.contains("0 tệp")));

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exam_collect_two_phase_deletes_only_after_verified_receipt() {
        let dir = temp_data_dir("examcollect");
        // Giáo viên chọn thư mục thu riêng: bài nằm thẳng dưới đó.
        let collect_dir = dir.join("BaiKiemTra");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        server
            .update_paths_settings(None, Some(collect_dir.to_string_lossy().into_owned()))
            .unwrap();
        let port = server.bound_tcp_port();
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        let snap = |server: &TeacherServerHandle| server.connected_stations()[0].clone();
        let recv_until = |client: &mut TcpStream,
                          session: &mut SecureSession,
                          want: &str|
         -> TeacherPacket {
            for _ in 0..20 {
                let packet = recv_teacher(client, session);
                let name = format!("{packet:?}");
                if name.starts_with(want) {
                    return packet;
                }
            }
            panic!("không nhận được gói {want}");
        };


        // Không có gói xóa nào tới: chỉ chấp nhận RequestThumb keepalive
        // chen ngang, mọi gói khác đều là lỗi.
        fn assert_no_delete_packet(client: &mut TcpStream, session: &mut SecureSession) {
            client
                .set_read_timeout(Some(Duration::from_millis(400)))
                .unwrap();
            for _ in 0..3 {
                match read_frame(client) {
                    Err(_) => break,
                    Ok(frame) => {
                        let packet =
                            TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
                        assert!(
                            matches!(packet, TeacherPacket::RequestThumb { .. }),
                            "không được gửi gói xóa, nhận: {packet:?}"
                        );
                    }
                }
            }
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
        }

        // USB status từ agent cập nhật snapshot.
        send_agent(&mut client, &mut session, &AgentPacket::UsbLockStatus {
            locked: true,
            error: "chưa ghi được USBSTOR".into(),
        });
        assert!(wait_until(1000, || snap(&server).usb_locked
            && snap(&server).usb_lock_error.contains("USBSTOR")));

        // Pha 1: thu kiểm tra 2 tệp, ack khớp số tệp/dung lượng.
        server
            .send_collect(
                Some(&["MAY01".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 50,
                    source_dir: "NopBai".into(),
                    max_bytes: 1_000_000,
                },
                true,
            )
            .unwrap();
        let _ = recv_until(&mut client, &mut session, "CollectFiles");
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 50,
            relative_path: "BaiLam.docx".into(),
            data: b"12345".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 50,
            relative_path: "Nhom1/Bai2.py".into(),
            data: b"abc".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 50,
            ok: true,
            summary: "Đã thu 2 tệp (8 bytes) từ 'NopBai'".into(),
        });
        // Pha 2: chỉ lúc này gói xóa mới được gửi, đúng danh sách đã thu.
        match recv_until(&mut client, &mut session, "DeleteCollectedFiles") {
            TeacherPacket::DeleteCollectedFiles {
                request_id,
                source_dir,
                relative_paths,
                checks,
            } => {
                assert_eq!(request_id, 50 | (1u64 << 63));
                assert_eq!(source_dir, "NopBai");
                assert_eq!(relative_paths, vec!["BaiLam.docx", "Nhom1/Bai2.py"]);
                // checks song song: size + SHA-256 dữ liệu đã nhận.
                assert_eq!(
                    checks,
                    vec![
                        (5, hex_encode(&sha256(b"12345"))),
                        (3, hex_encode(&sha256(b"abc"))),
                    ]
                );
            }
            other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
        }
        let s = snap(&server);
        assert!(
            s.collected_dir.starts_with(&collect_dir.to_string_lossy().into_owned()),
            "{}",
            s.collected_dir
        );
        assert!(!s.collected_dir.contains("BaiDaThu"), "{}", s.collected_dir);
        assert!(s.last_collect_summary.contains("kiểm chứng đủ 2 tệp"), "{}", s.last_collect_summary);
        assert_eq!(server.collected_open_target(), PathBuf::from(&s.collected_dir));
        // Agent ack đã xóa: nhật ký ghi rõ.
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 50 | (1u64 << 63),
            ok: true,
            summary: "Chế độ kiểm tra: đã xóa 2/2 tệp đã thu trong Desktop\\NopBai".into(),
        });
        assert!(wait_until(1000, || server
            .recent_acks()
            .iter()
            .any(|(_, _, ok, text)| *ok && text.contains("đã xóa 2/2 tệp"))));

        // Thu rỗng ở chế độ kiểm tra: tuyệt đối không gửi gói xóa.
        server
            .send_collect(
                Some(&["MAY01".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 51,
                    source_dir: "NopBai".into(),
                    max_bytes: 1_000_000,
                },
                true,
            )
            .unwrap();
        let _ = recv_until(&mut client, &mut session, "CollectFiles");
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 51,
            ok: false,
            summary: "Học sinh chưa đặt file vào Desktop\\NopBai — chưa thu được tệp nào".into(),
        });
        assert!(wait_until(1000, || snap(&server)
            .last_collect_summary
            .contains("KHÔNG xóa bài")));
        assert_no_delete_packet(&mut client, &mut session);

        // Số liệu ack lệch với tệp đã lưu: không xóa.
        server
            .send_collect(
                Some(&["MAY01".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 52,
                    source_dir: "NopBai".into(),
                    max_bytes: 1_000_000,
                },
                true,
            )
            .unwrap();
        let _ = recv_until(&mut client, &mut session, "CollectFiles");
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 52,
            relative_path: "Bai3.docx".into(),
            data: b"xyz".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 52,
            ok: true,
            summary: "Đã thu 2 tệp (99 bytes) từ 'NopBai'".into(),
        });
        assert!(wait_until(1000, || snap(&server)
            .last_collect_summary
            .contains("KHÔNG xóa bài")));
        assert_no_delete_packet(&mut client, &mut session);

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exam_delete_decision_rejects_every_unverified_case() {
        let dir = temp_data_dir("examdecision");
        fs::create_dir_all(&dir).unwrap();
        let saved = dir.join("Bai.docx");
        fs::write(&saved, b"1234").unwrap();
        let mut session = CollectSession::new(true, "NopBai".to_string());
        session.file_count = 1;
        session.total_bytes = 4;
        session.files.push(CollectedFileRecord {
            relative_path: "Bai.docx".into(),
            saved_path: saved.clone(),
            bytes: 4,
            sha256_hex: hex_encode(&sha256(b"1234")),
        });
        assert_eq!(
            exam_delete_decision(true, "Đã thu 1 tệp (4 bytes) từ 'NopBai'", &session).unwrap(),
            (
                vec!["Bai.docx".to_string()],
                vec![(4, hex_encode(&sha256(b"1234")))]
            )
        );
        // Ack lỗi, thu rỗng, lệch dung lượng, lưu lỗi, sai thư mục nguồn.
        assert!(exam_delete_decision(false, "Đã thu 1 tệp (4 bytes)", &session).is_err());
        assert!(exam_delete_decision(true, "Đã thu 1 tệp (9 bytes)", &session).is_err());
        assert!(exam_delete_decision(true, "không rõ", &session).is_err());
        let mut empty = CollectSession::new(true, "NopBai".to_string());
        assert!(exam_delete_decision(true, "Đã thu 0 tệp (0 bytes)", &empty).is_err());
        empty.save_error = true;
        assert!(exam_delete_decision(true, "Đã thu 0 tệp (0 bytes)", &empty).is_err());
        let mut wrong_dir = session.clone();
        wrong_dir.source_dir = "BaiTap".to_string();
        assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &wrong_dir).is_err());
        // Tệp đã lưu bị mất/sai dung lượng trên máy giáo viên.
        fs::write(&saved, b"12").unwrap();
        assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &session).is_err());
        // Cùng dung lượng nhưng khác nội dung cũng bị từ chối (SHA-256).
        fs::write(&saved, b"9999").unwrap();
        assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &session).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_collected_only_for_pending_request_of_that_station_and_capped() {
        let dir = temp_data_dir("collectguard");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();
        let (mut c1, mut s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
        let (mut c2, mut s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
        assert!(wait_until(1000, || server.connected_stations().len() == 2));

        // Chưa có lệnh thu nào: tệp tự gửi bị từ chối, không ghi đĩa.
        send_agent(&mut c1, &mut s1, &AgentPacket::FileCollected {
            request_id: 999,
            relative_path: "TuGui.docx".into(),
            data: b"evil".to_vec(),
        });
        assert!(wait_until(1000, || server
            .recent_acks()
            .iter()
            .any(|(_, id, ok, text)| *id == 999 && !ok && text.contains("không thuộc yêu cầu"))));
        assert!(server
            .connected_stations()
            .iter()
            .all(|st| st.collected_files.is_empty()));

        // Giáo viên chỉ thu của MAY01 (request 60): MAY02 gửi cùng
        // request_id vẫn bị từ chối vì không phải phiên của máy đó.
        server
            .send_collect(
                Some(&["MAY01".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 60,
                    source_dir: "NopBai".into(),
                    max_bytes: MAX_COLLECT_BYTES,
                },
                false,
            )
            .unwrap();
        send_agent(&mut c2, &mut s2, &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "SaiMay.docx".into(),
            data: b"evil".to_vec(),
        });
        assert!(wait_until(1000, || server
            .recent_acks()
            .iter()
            .filter(|(_, id, ok, _)| *id == 60 && !ok)
            .count()
            >= 1));
        assert!(server
            .connected_stations()
            .iter()
            .all(|st| st.collected_files.is_empty()));

        // Trần 500 MB mỗi phiên: giả lập đã nhận gần trần, tệp vượt bị
        // từ chối + báo, tệp vừa đúng trần thì nhận.
        {
            let mut guard = server.shared.stations.lock().unwrap();
            let session = guard
                .get_mut("MAY01")
                .unwrap()
                .collect_sessions
                .get_mut(&60)
                .unwrap();
            session.total_bytes = MAX_COLLECT_BYTES - 2;
        }
        send_agent(&mut c1, &mut s1, &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "VuotTran.docx".into(),
            data: b"123".to_vec(),
        });
        assert!(wait_until(1000, || server
            .recent_acks()
            .iter()
            .any(|(_, id, ok, text)| *id == 60 && !ok && text.contains("vượt trần"))));
        send_agent(&mut c1, &mut s1, &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "VuaTran.docx".into(),
            data: b"12".to_vec(),
        });
        assert!(wait_until(1000, || server
            .connected_stations()
            .iter()
            .find(|st| st.machine_id == "MAY01")
            .map(|st| st.collected_files.len() == 1)
            .unwrap_or(false)));
        {
            let guard = server.shared.stations.lock().unwrap();
            let session = guard
                .get("MAY01")
                .unwrap()
                .collect_sessions
                .get(&60)
                .unwrap();
            assert_eq!(session.total_bytes, MAX_COLLECT_BYTES);
            assert_eq!(session.files.len(), 1);
            assert_eq!(session.files[0].sha256_hex, hex_encode(&sha256(b"12")));
        }

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn attendance_edit_only_updates_display_for_current_period_and_room() {
        let now = LocalDateTime::new("2026-12-29", "09:00:00").unwrap();
        let mut entry = AttendanceEntry {
            id: "x".into(),
            room: "Phòng Tin 1".into(),
            class_name: "7A9".into(),
            date: "2026-12-29".into(),
            period: period_for_time(9, 0),
            machine_id: "MAY01".into(),
            machine_number: "1".into(),
            user_name: "hs".into(),
            student_name: "Nguyễn Văn A".into(),
            checked_at: "2026-12-29T09:00:00".into(),
            updated_at: String::new(),
        };
        assert!(attendance_edit_updates_display(&entry, &now, "Phòng Tin 1"));
        // Tiết cũ cùng ngày/phòng: không ghi đè tên tiết hiện tại.
        entry.period = period_for_time(7, 0);
        assert!(!attendance_edit_updates_display(&entry, &now, "Phòng Tin 1"));
        // Đúng tiết nhưng phòng khác / ngày khác: cũng không.
        entry.period = period_for_time(9, 0);
        assert!(!attendance_edit_updates_display(&entry, &now, "Phòng Tin 2"));
        entry.date = "2026-12-28".into();
        assert!(!attendance_edit_updates_display(&entry, &now, "Phòng Tin 1"));
    }

    #[test]
    fn exam_collect_with_old_agent_sends_legacy_delete_without_checks() {
        // Agent cũ (Hello không cờ khả năng): teacher mới vẫn thu kiểm
        // tra được, gói xóa gửi dạng cũ không checks (agent cũ decode
        // được, xóa theo đường dẫn) thay vì byte thừa ngắt phiên.
        let dir = temp_data_dir("examoldagent");
        fs::create_dir_all(&dir).unwrap();
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();
        let (mut client, mut session) =
            connect_agent_with_capabilities(port, TEST_SECRET, "MAY01", "HS MAY01", 0);
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        server
            .send_collect(
                Some(&["MAY01".to_string()]),
                &TeacherPacket::CollectFiles {
                    request_id: 70,
                    source_dir: "NopBai".into(),
                    max_bytes: 1_000_000,
                },
                true,
            )
            .unwrap();
        // Bỏ qua CollectFiles (+ SetBubble/keepalive chen ngang).
        loop {
            if matches!(recv_teacher(&mut client, &mut session), TeacherPacket::CollectFiles { .. }) {
                break;
            }
        }
        send_agent(&mut client, &mut session, &AgentPacket::FileCollected {
            request_id: 70,
            relative_path: "BaiLam.txt".into(),
            data: b"bai lam".to_vec(),
        });
        send_agent(&mut client, &mut session, &AgentPacket::ActionAck {
            request_id: 70,
            ok: true,
            summary: "Đã thu 1 tệp (7 bytes) từ 'NopBai'".into(),
        });
        loop {
            match recv_teacher(&mut client, &mut session) {
                TeacherPacket::DeleteCollectedFiles { relative_paths, checks, .. } => {
                    assert_eq!(relative_paths, vec!["BaiLam.txt"]);
                    assert!(checks.is_empty(), "agent cũ không được nhận checks: {checks:?}");
                    break;
                }
                TeacherPacket::RequestThumb { .. } => continue,
                other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
            }
        }
        // Phiên còn nguyên sau gói xóa dạng cũ.
        assert!(wait_until(1000, || server
            .connected_stations()
            .iter()
            .any(|st| st.last_collect_summary.contains("agent cũ"))));
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_teacher_packet_is_rejected_before_seal_counter_advances() {
        // Gói vượt MAX_FRAME_BYTES phải bị từ chối trước seal(): counter
        // AEAD không tăng nên gói hợp lệ gửi ngay sau vẫn xác thực được
        // phía agent (không lệch counter, không ngắt phiên).
        let dir = temp_data_dir("oversizepacket");
        fs::create_dir_all(&dir).unwrap();
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        let huge = TeacherPacket::PushFile {
            request_id: 1,
            dest_subdir: String::new(),
            filename: "big.bin".into(),
            data: vec![0u8; MAX_FRAME_BYTES],
            open_mode: 0,
            open_subdir: String::new(),
        };
        let err = server.send_to_station("MAY01", &huge).unwrap_err();
        assert!(err.contains("vượt quá giới hạn"), "{err}");
        // Gói nhỏ gửi tiếp phải tới nơi và giải mã được (counter khớp).
        server
            .send_to_station("MAY01", &TeacherPacket::RequestThumb { request_id: 42 })
            .unwrap();
        loop {
            match recv_teacher(&mut client, &mut session) {
                TeacherPacket::RequestThumb { request_id: 42 } => break,
                TeacherPacket::RequestThumb { .. } => continue,
                other => panic!("Expected RequestThumb 42, got {other:?}"),
            }
        }
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn layout_is_per_room_legacy_migrates_and_switch_clears_room_state() {
        const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
        let dir = temp_data_dir("layoutrooms");
        fs::create_dir_all(&dir).unwrap();
        // Sơ đồ chung của bản cũ.
        fs::write(dir.join("room_layout.json"), "{\"rows\":[\"cu\"]}").unwrap();
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        // Phòng đầu tiên nhận sơ đồ cũ về tệp riêng của mình.
        assert_eq!(server.load_layout_json().as_deref(), Some("{\"rows\":[\"cu\"]}"));
        assert!(!dir.join("room_layout.json").exists(), "tệp chung cũ đã migrate");
        assert!(layout_path(&dir, "Phòng Tin 1").exists());
        server.save_layout_json("{\"rows\":[\"phong1\"]}").unwrap();

        // Trạng thái tạm của phòng 1.
        let room1_generation = active_room_snapshot(&server.shared).generation;
        push_classroom_log(&server.shared, room1_generation, "MAY01", 1, true, "ack phòng 1".into());
        assert_eq!(server.recent_acks().len(), 1);
        *server.shared.latest_collected_dir.lock().unwrap() =
            Some((room1_generation, dir.join("BaiDaThu").join("Phòng Tin 1")));
        server
            .shared
            .recent_violations
            .lock()
            .unwrap()
            .push((room1_generation, SafetyViolationEvent {
                timestamp_iso: "2026-12-29T07:00:00Z".into(),
                machine_id: "MAY01".into(),
                student_name: "A".into(),
                category: ViolationCategory::BlockedGame,
                matched_rule: "game".into(),
                detail: "x".into(),
                auto_locked: false,
                process_terminated: false,
            }));

        // Chuyển phòng: trạng thái tạm bị xóa, sơ đồ phòng 2 trống
        // (không mang sơ đồ phòng 1 sang).
        server.switch_room("Phòng Tin 2", KEY2).unwrap();
        assert!(server.recent_acks().is_empty());
        assert!(server.recent_violations().is_empty());
        assert!(server
            .shared
            .latest_collected_dir
            .lock()
            .unwrap()
            .is_none());
        assert_eq!(server.load_layout_json(), None);
        // Gói FileCollected/SafetyViolation của phòng 1 ghi xong SAU khi
        // đã chuyển phòng (gắn generation cũ) không được hiện trong
        // phòng 2: recent_violations lọc theo generation, thư mục thu
        // gần nhất của phòng cũ không thành của phòng mới.
        server
            .shared
            .recent_violations
            .lock()
            .unwrap()
            .push((room1_generation, SafetyViolationEvent {
                timestamp_iso: "2026-12-29T07:01:00Z".into(),
                machine_id: "MAY01".into(),
                student_name: "A".into(),
                category: ViolationCategory::BlockedGame,
                matched_rule: "game".into(),
                detail: "gói ghi dở của phòng cũ".into(),
                auto_locked: false,
                process_terminated: false,
            }));
        assert!(server.recent_violations().is_empty());
        // Ack của phòng 1 ghi xong SAU khi đã chuyển phòng (gói xử lý
        // dở, gắn generation cũ) không lọt vào /api/acks phòng 2;
        // ack đúng generation phòng 2 thì hiện bình thường.
        push_classroom_log(&server.shared, room1_generation, "MAY01", 2, true, "ack ghi dở của phòng cũ".into());
        assert!(server.recent_acks().is_empty(), "ack phòng cũ không hiện trong phòng mới");
        let room2_generation = active_room_snapshot(&server.shared).generation;
        push_classroom_log(&server.shared, room2_generation, "MAY02", 3, true, "ack phòng 2".into());
        let acks = server.recent_acks();
        assert_eq!(acks.len(), 1);
        assert_eq!(acks[0].3, "ack phòng 2");
        let stale_dir = dir.join("BaiDaThu").join("Phòng Tin 1").join("cu");
        fs::create_dir_all(&stale_dir).unwrap();
        *server.shared.latest_collected_dir.lock().unwrap() =
            Some((room1_generation, stale_dir.clone()));
        assert_ne!(server.collected_open_target(), stale_dir);
        server.save_layout_json("{\"rows\":[\"phong2\"]}").unwrap();
        assert_ne!(
            layout_path(&dir, "Phòng Tin 1"),
            layout_path(&dir, "Phòng Tin 2")
        );

        // Quay lại phòng 1: sơ đồ phòng 1 còn nguyên.
        server.switch_room("Phòng Tin 1", TEST_SECRET).unwrap();
        assert_eq!(
            server.load_layout_json().as_deref(),
            Some("{\"rows\":[\"phong1\"]}")
        );

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn machine_number_persists_per_room_and_bubble_pushed_on_reconnect() {
        let dir = temp_data_dir("machinenum");
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let port = server.bound_tcp_port();

        // Assign while offline: saved, nothing sent.
        assert_eq!(server.assign_machine_number("MAY07", "07").unwrap(), 0);
        assert!(server.assign_machine_number("MAY07", "").is_err());
        assert!(server.assign_machine_number("MAY07", "07<script>").is_err());
        assert!(dir.join("machine_numbers.tsv").exists());

        // Connect: bubble auto-pushed with saved number, chat off.
        let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY07", "HS MAY07");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        let frame = read_frame(&mut client).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        assert_eq!(
            packet,
            TeacherPacket::SetBubble {
                request_id: 0,
                enabled: true,
                locked: false,
                machine_number: "07".into(),
                chat_enabled: false,
            }
        );
        let snap = server.connected_stations()[0].clone();
        assert_eq!(snap.machine_number, "07");
        assert!(snap.bubble_enabled && !snap.chat_enabled);
        // Rule defaults mirror always-on SafeGuard.
        assert!(!snap.internet_lock && snap.app_lock && snap.sensitive_keywords && snap.coccoc_lock);

        // Edit while online: pushed immediately, snapshot updated.
        assert_eq!(server.assign_machine_number("MAY07", "07B").unwrap(), 1);
        let frame = read_frame(&mut client).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        assert!(matches!(packet, TeacherPacket::SetBubble { ref machine_number, .. } if machine_number == "07B"));
        assert_eq!(server.connected_stations()[0].machine_number, "07B");

        // Rules: partial update merges into one full SetRules (tag 118)
        // per station; stored state follows what was sent.
        server
            .send_rules(Some(&["MAY07".to_string()]), 60, Some(true), None, Some(false), None)
            .unwrap();
        let frame = read_frame(&mut client).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        assert_eq!(
            packet,
            TeacherPacket::SetRules {
                request_id: 60,
                internet_lock: true,
                app_lock: true,
                sensitive_keywords: false,
                coccoc_lock: true,
            }
        );
        let snap = server.connected_stations()[0].clone();
        assert!(snap.internet_lock && !snap.sensitive_keywords && snap.app_lock && snap.coccoc_lock);
        // Toggling the remaining rules works the same way.
        server
            .send_rules(Some(&["MAY07".to_string()]), 61, None, Some(false), None, Some(false))
            .unwrap();
        let frame = read_frame(&mut client).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        assert_eq!(
            packet,
            TeacherPacket::SetRules {
                request_id: 61,
                internet_lock: true,
                app_lock: false,
                sensitive_keywords: false,
                coccoc_lock: false,
            }
        );
        let snap = server.connected_stations()[0].clone();
        assert!(snap.internet_lock && !snap.app_lock && !snap.sensitive_keywords && !snap.coccoc_lock);

        // Persistence survives a fresh load from disk, scoped by room.
        let loaded = load_machine_numbers(&dir);
        assert_eq!(
            loaded.get(&("Phòng Tin 1".to_string(), "MAY07".to_string())).map(|v| v.as_str()),
            Some("07B")
        );
        assert!(!loaded.contains_key(&("Phòng Khác".to_string(), "MAY07".to_string())));

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn machine_number_stale_snapshot_does_not_overwrite_newer() {
        // Ghi đĩa ngoài khóa: bản chụp cũ (seq 1) ghi chậm, commit sau
        // bản mới (seq 2) thì bị bỏ, không ghi ngược mất số máy mới.
        let dir = temp_data_dir("machinenumseq");
        fs::create_dir_all(&dir).unwrap();
        let persisted = Mutex::new(0u64);
        let map = |number: &str| {
            BTreeMap::from([(
                ("Phòng Tin 1".to_string(), "MAY01".to_string()),
                number.to_string(),
            )])
        };
        let tmp_old = write_machine_numbers_tmp(&dir, &map("01"), 1).unwrap();
        let tmp_new = write_machine_numbers_tmp(&dir, &map("02"), 2).unwrap();
        assert!(commit_machine_numbers_tmp(&dir, &tmp_new, 2, &persisted).unwrap());
        assert!(!commit_machine_numbers_tmp(&dir, &tmp_old, 1, &persisted).unwrap());
        assert!(!tmp_old.exists(), "tệp tạm bản cũ được dọn");
        let loaded = load_machine_numbers(&dir);
        assert_eq!(
            loaded
                .get(&("Phòng Tin 1".to_string(), "MAY01".to_string()))
                .map(|v| v.as_str()),
            Some("02")
        );
        // Rename lỗi (đích nằm dưới một tệp thường, không phải thư
        // mục): tệp tạm `.tmp.{seq}` phải được dọn và seq đã lưu
        // không tăng, để lần lưu sau thử lại được.
        let not_a_dir = dir.join("khong-phai-thu-muc");
        fs::write(&not_a_dir, b"x").unwrap();
        let tmp_fail = write_machine_numbers_tmp(&dir, &map("03"), 3).unwrap();
        assert!(commit_machine_numbers_tmp(&not_a_dir, &tmp_fail, 3, &persisted).is_err());
        assert!(!tmp_fail.exists(), "tệp tạm được dọn khi rename lỗi");
        assert_eq!(*persisted.lock().unwrap(), 2, "seq đã lưu không tăng khi rename lỗi");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collected_open_target_and_snapshot_follow_room_generation() {
        const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
        let dir = temp_data_dir("collectgen");
        // Thư mục thu phòng 2 tạo trước, phòng 1 tạo sau (mtime mới
        // hơn): sau khi chuyển sang phòng 2, quét đĩa vẫn chỉ được
        // trả thư mục của phòng 2.
        let room2_session = dir
            .join("BaiDaThu")
            .join("Phòng Tin 2")
            .join("2026-12-29")
            .join("090000_MAY01");
        fs::create_dir_all(&room2_session).unwrap();
        let room1_session = dir
            .join("BaiDaThu")
            .join("Phòng Tin 1")
            .join("2026-12-29")
            .join("100000_MAY01");
        fs::create_dir_all(&room1_session).unwrap();

        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        assert_eq!(server.collected_open_target(), room1_session);
        server.switch_room("Phòng Tin 2", KEY2).unwrap();
        assert_eq!(server.collected_open_target(), room2_session);

        // Máy thuộc generation cũ còn sót trong map (khoảng đua lúc
        // chuyển phòng) không hiện trong snapshot/thumb phòng mới.
        let port = server.bound_tcp_port();
        let (_client, _session) = connect_agent(port, KEY2, "MAY01", "HS MAY01");
        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        {
            let mut guard = server.shared.stations.lock().unwrap();
            let st = guard.get_mut("MAY01").unwrap();
            st.collected_dir = room1_session.to_string_lossy().into_owned();
            st.room_generation -= 1;
        }
        assert!(server.connected_stations().is_empty());
        assert!(server.latest_thumb("MAY01").is_none());

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
