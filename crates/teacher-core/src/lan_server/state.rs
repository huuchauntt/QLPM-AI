use super::*;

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
    pub agent_version: String,
    pub update_supported: bool,
    pub exam_supported: bool,
    /// Agent hỗ trợ kiểm tra đợt 2 (AGENT_CAP_EXAM_V2).
    pub exam_v2_supported: bool,
    /// Agent hỗ trợ thi thực hành hỗn hợp đợt 3 (AGENT_CAP_EXAM_V3).
    pub exam_v3_supported: bool,
    /// Agent hỗ trợ phòng chờ kiểu B (AGENT_CAP_EXAM_V4).
    pub exam_v4_supported: bool,
    pub agent_capabilities: u32,
    /// Lần cuối nhận gói tin từ máy (unix), cho kiểm tra sẵn sàng.
    pub last_seen_unix: Option<i64>,
    pub update_state: String,
    pub update_percent: u8,
    pub update_message: String,
}

/// One in-flight homework collection, grouped by (station, request_id) so
/// every FileCollected of the same request lands in a single directory.
#[derive(Debug, Clone)]
pub(super) struct CollectedFileRecord {
    pub(super) relative_path: String,
    pub(super) saved_path: PathBuf,
    pub(super) bytes: u64,
    /// SHA-256 (hex) của đúng dữ liệu đã nhận/lưu, gửi kèm gói xóa pha
    /// 2 (`checks`) để agent chỉ xóa tệp còn khớp nội dung đã thu.
    pub(super) sha256_hex: String,
}

#[derive(Debug, Clone)]
pub(super) struct CollectSession {
    pub(super) dir: Option<PathBuf>,
    pub(super) file_count: usize,
    /// Tổng dung lượng đã nhận + đã giữ chỗ cho tệp đang ghi; không bao
    /// giờ vượt `MAX_COLLECT_BYTES` (500 MB) cho một phiên thu.
    pub(super) total_bytes: u64,
    pub(super) created: Instant,
    /// Chế độ kiểm tra: thu + kiểm chứng xong mới xóa bài trên máy HS.
    pub(super) exam: bool,
    pub(super) source_dir: String,
    pub(super) files: Vec<CollectedFileRecord>,
    /// Có tệp FileCollected nào lưu lỗi trên máy giáo viên không.
    pub(super) save_error: bool,
}

impl CollectSession {
    pub(super) fn new(exam: bool, source_dir: String) -> Self {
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

pub(super) struct StationState {
    pub(super) conn_id: u64,
    /// Cờ khả năng agent quảng bá trong Hello (0 = agent cũ). Quyết định
    /// teacher có gửi `checks` kèm gói xóa bài kiểm tra hay gửi gói dạng
    /// cũ mà agent cũ decode được.
    pub(super) agent_capabilities: u32,
    pub(super) device_token_hash: String,
    /// Room generation this station authenticated under. A room switch
    /// bumps the generation and disconnects every older station.
    pub(super) room_generation: u64,
    pub(super) machine_id: String,
    pub(super) hostname: String,
    pub(super) student_name: String,
    pub(super) user_name: String,
    pub(super) mac_address: String,
    pub(super) peer_addr: String,
    pub(super) active_app: String,
    pub(super) window_title: String,
    pub(super) cpu_pct: u8,
    pub(super) ram_pct: u8,
    pub(super) locked: bool,
    pub(super) running_apps: Vec<String>,
    pub(super) latest_thumb: Option<Arc<(String, Vec<u8>)>>,
    pub(super) thumb_seq: u64,
    pub(super) violations_count: usize,
    pub(super) collected_files: Vec<String>,
    pub(super) last_ack: Option<(u64, bool, String)>,
    pub(super) hand: bool,
    pub(super) help: bool,
    pub(super) done: bool,
    pub(super) student_message: String,
    pub(super) student_event_at: String,
    pub(super) checkin_pending: bool,
    pub(super) collected_dir: String,
    pub(super) last_collect_summary: String,
    pub(super) machine_number: String,
    pub(super) bubble_enabled: bool,
    pub(super) bubble_locked: bool,
    pub(super) chat_enabled: bool,
    pub(super) internet_lock: bool,
    pub(super) app_lock: bool,
    pub(super) sensitive_keywords: bool,
    pub(super) coccoc_lock: bool,
    pub(super) usb_locked: bool,
    pub(super) usb_lock_error: String,
    pub(super) agent_version: String,
    pub(super) last_seen_unix: Option<i64>,
    pub(super) update_state: String,
    pub(super) update_percent: u8,
    pub(super) update_message: String,
    /// In-flight collections by request_id (dir created on first file).
    pub(super) collect_sessions: BTreeMap<u64, CollectSession>,
    pub(super) ready: bool,
    pub(super) writer: Arc<Mutex<StationWriter>>,
}

/// Write half of a station connection: the socket plus its encrypted session
/// (used only for sealing teacher -> agent frames).
pub(super) struct StationWriter {
    pub(super) stream: TcpStream,
    pub(super) session: SecureSession,
}

impl StationState {
    pub(super) fn snapshot(&self) -> ConnectedStationSnapshot {
        let (thumb_format, thumb_size) = self
            .latest_thumb
            .as_ref()
            .map(|entry| (entry.0.clone(), entry.1.len()))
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
            agent_version: self.agent_version.clone(),
            update_supported: self.agent_capabilities
                & qlpm_common::wire::AGENT_CAP_SELF_UPDATE_ED25519
                != 0,
            exam_supported: self.agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM != 0,
            exam_v2_supported: self.agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V2 != 0,
            exam_v3_supported: self.agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0,
            exam_v4_supported: self.agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V4 != 0,
            agent_capabilities: self.agent_capabilities,
            last_seen_unix: self.last_seen_unix,
            update_state: self.update_state.clone(),
            update_percent: self.update_percent,
            update_message: self.update_message.clone(),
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
pub(super) struct ActiveRoom {
    pub(super) name: String,
    pub(super) derived_key: String,
    pub(super) generation: u64,
}

/// Lease khóa của một ca kiểm tra trên một máy học sinh: trạng thái
/// khóa Internet/USB/ứng dụng chụp TRƯỚC khi ca thi áp khóa, cùng phần
/// khóa ca thi thật sự áp dụng. Kết thúc ca, giáo viên chỉ hoàn nguyên
/// đúng phần ca thi đã áp về trạng thái chụp trước đó; khóa đã có từ
/// trước ca (giáo viên khóa tay) không bị mở. Lease sống ngoài
/// `StationState` (máy ngắt kết nối là station bị xóa) và được lưu
/// xuống `data_dir/exam_lock_leases.tsv` để máy giáo viên khởi động
/// lại giữa ca vẫn hoàn nguyên đúng.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExamLockLease {
    pub(super) session_id: String,
    pub(super) pre_internet: bool,
    pub(super) pre_usb: bool,
    pub(super) pre_app: bool,
    pub(super) applied_internet: bool,
    pub(super) applied_usb: bool,
    pub(super) applied_app: bool,
}

impl ExamLockLease {
    /// Chụp lease mới, hoặc mở rộng lease đang giữ: ca mới bắt đầu khi
    /// lease cũ chưa hoàn nguyên (máy ngoại tuyến lúc kết thúc ca cũ)
    /// thì giữ nguyên trạng thái "trước ca" sớm nhất — đó mới là trạng
    /// thái thật trước mọi khóa của kiểm tra — và hợp phần đã áp dụng.
    /// Chụp lại cùng ca (kết nối lại, mở lại bài) không bao giờ ghi đè
    /// trạng thái trước ca bằng trạng thái đang khóa của ca.
    pub(super) fn capture_or_extend(
        existing: Option<ExamLockLease>,
        session_id: &str,
        pre: (bool, bool, bool),
        applied: (bool, bool, bool),
    ) -> ExamLockLease {
        match existing {
            Some(mut lease) => {
                lease.session_id = session_id.to_string();
                lease.applied_internet |= applied.0;
                lease.applied_usb |= applied.1;
                lease.applied_app |= applied.2;
                lease
            }
            None => ExamLockLease {
                session_id: session_id.to_string(),
                pre_internet: pre.0,
                pre_usb: pre.1,
                pre_app: pre.2,
                applied_internet: applied.0,
                applied_usb: applied.1,
                applied_app: applied.2,
            },
        }
    }

    /// Kế hoạch hoàn nguyên `(internet, usb, app)`: `Some(trạng thái
    /// trước ca)` cho đúng phần ca thi đã áp dụng, `None` cho phần ca
    /// thi không chạm tới (không gửi lệnh, không đổi trạng thái giáo
    /// viên đã đặt).
    pub(super) fn restore_plan(&self) -> (Option<bool>, Option<bool>, Option<bool>) {
        (
            self.applied_internet.then_some(self.pre_internet),
            self.applied_usb.then_some(self.pre_usb),
            self.applied_app.then_some(self.pre_app),
        )
    }
}

/// Trạng thái khóa cuối cùng máy giáo viên biết của một máy học sinh
/// (Internet/USB/ứng dụng + hai quy tắc đi kèm trong `SetRules`), giữ
/// ngoài `StationState` theo (tên phòng, machine_id) và lưu bền vững
/// xuống `data_dir/station_lock_states.tsv`.
///
/// Vì sao cần: agent giữ trạng thái khóa qua ngắt kết nối (quy tắc
/// trong bộ nhớ tiến trình, khóa USB đã lưu), nhưng `StationState`
/// phía giáo viên bị xóa khi máy ngắt và tạo lại với mặc định
/// (Internet/USB mở, ứng dụng khóa) khi kết nối lại. Không nhớ trạng
/// thái cũ thì lease ca thi chụp lúc máy kết nối lại giữa ca sẽ ghi
/// mặc định đó thành "trước ca" và kết thúc ca mở oan khóa giáo viên
/// đã khóa tay trước ca (hoặc khóa lại ứng dụng giáo viên đã mở tay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StationLockState {
    pub(super) internet: bool,
    pub(super) usb: bool,
    pub(super) app: bool,
    pub(super) sensitive_keywords: bool,
    pub(super) coccoc: bool,
}

impl Default for StationLockState {
    /// Mặc định của agent khi chưa có lệnh giáo viên nào: khóa cứng
    /// Internet/USB tắt, khóa ứng dụng/từ khóa/Cốc Cốc bật.
    fn default() -> Self {
        StationLockState {
            internet: false,
            usb: false,
            app: true,
            sensitive_keywords: true,
            coccoc: true,
        }
    }
}

pub(super) struct ServerShared {
    pub(super) bound_tcp_port: u16,
    pub(super) active_room: RwLock<ActiveRoom>,
    pub(super) active_connections: AtomicUsize,
    pub(super) data_dir: PathBuf,
    pub(super) shutdown: AtomicBool,
    pub(super) next_conn_id: AtomicU64,
    pub(super) stations: Mutex<BTreeMap<String, StationState>>,
    /// Nhật ký lớp học (`/api/acks`) gắn room generation của kết nối
    /// đã gửi gói: gói của phòng cũ ghi xong sau khi đã chuyển phòng
    /// (xử lý dở lúc chuyển) không được hiện trong phòng mới —
    /// `recent_acks` lọc theo generation đang phục vụ, giống
    /// `recent_violations`. `switch_room` vẫn xóa sạch như lớp chắn
    /// thứ hai.
    pub(super) global_acks: Mutex<Vec<(u64, String, u64, bool, String)>>,
    /// Vi phạm gần đây gắn room generation của kết nối đã gửi: gói đang
    /// ghi dở lúc chuyển phòng không được hiện trong phòng mới.
    pub(super) recent_violations: Mutex<Vec<(u64, SafetyViolationEvent)>>,
    pub(super) connection_events: Mutex<VecDeque<ConnectionEvent>>,
    pub(super) probe_seen: Mutex<BTreeMap<String, Instant>>,
    pub(super) log_mutex: Mutex<()>,
    pub(super) layout_mutex: Mutex<()>,
    /// Most recent collection directory across all stations (for the
    /// "open collected folder" API); survives station disconnects. Gắn
    /// room generation của phiên thu: tệp ghi xong sau khi đã chuyển
    /// phòng không ghi ngược thành thư mục gần nhất của phòng mới.
    pub(super) latest_collected_dir: Mutex<Option<(u64, PathBuf)>>,
    /// Teacher-assigned machine numbers keyed by (room_name, machine_id),
    /// persisted to `data_dir/machine_numbers.tsv`.
    pub(super) machine_numbers: Mutex<BTreeMap<(String, String), String>>,
    /// Thứ tự bản chụp số máy: mỗi lần cập nhật map lấy một số tăng
    /// dần trong khóa map, ghi tệp tạm ngoài mọi khóa (tra cứu số máy
    /// không bao giờ chờ I/O đĩa), rồi chỉ rename đè khi bản chụp
    /// còn mới hơn bản đã lưu — hai lần ghi song song không đảo thứ
    /// tự làm mất số máy mới. `machine_numbers_persisted_seq` chỉ giữ
    /// trong lúc so thứ tự + rename, không giữ khi ghi/đọc đĩa.
    pub(super) machine_numbers_seq: AtomicU64,
    pub(super) machine_numbers_persisted_seq: Mutex<u64>,
    /// Last logged violation per (machine, category, rule) for dedupe, so
    /// a repeated detection does not flood the violation log/CSV.
    /// Giá trị gắn room generation để khóa chống trùng của phòng cũ
    /// không chặn cảnh báo đầu tiên của phòng mới.
    pub(super) violation_dedupe: Mutex<BTreeMap<String, (u64, Instant)>>,
    /// Persistent attendance list + activity log under `data_dir`
    /// (`DiemDanh/`, `NhatKyHoatDong/`); `records_mutex` serializes all
    /// file access so concurrent stations/HTTP edits cannot interleave.
    pub(super) records: RecordsStore,
    pub(super) records_mutex: Mutex<()>,
    /// Thư mục gửi/thu bài giáo viên đã chọn (lưu bền vững trong data_dir).
    pub(super) paths_settings: Mutex<PathsSettings>,
    /// Request ids of an in-flight folder send, so the per-file acks of
    /// intermediate files do not flood the classroom/activity logs: only
    /// failures and the final file's ack (the one that opens the sent
    /// folder) are logged, enriched with the folder name/total.
    pub(super) folder_ack_info: Mutex<BTreeMap<u64, FolderAckInfo>>,
    pub(super) broadcast: Arc<BroadcastController>,
    /// Lịch phòng máy (Mốc 3) lưu trong data_dir/LichPhong; khóa
    /// riêng để thao tác lịch không chờ điểm danh/nhật ký.
    pub(super) room_schedule: crate::room_schedule::RoomScheduleStore,
    pub(super) room_schedule_mutex: Mutex<()>,
    /// Hash mật khẩu giáo viên (lưu `server_data/teacher_password.conf`)
    /// + mã ghép nối một lần đang chờ (chỉ bộ nhớ). Xem `pairing.rs`.
    pub(super) teacher_password: Mutex<super::pairing::TeacherPasswordState>,
    pub(super) device_registry: Mutex<super::device_registry::DeviceRegistry>,
    pub(super) join_rate_limiter: Mutex<super::device_registry::JoinRateLimiter>,
    pub(super) update_job: Mutex<Option<super::update::UpdateJob>>,
    /// Cặp khóa Ed25519 ký gói cập nhật máy học sinh. Khóa riêng chỉ ở
    /// `data_dir/update_signing_key.conf` phía giáo viên (sinh một lần,
    /// xem `update::load_or_create_update_signing_key`); khóa công khai
    /// gửi cho bộ cài qua ghép nối để ghim, chữ ký đi trong
    /// `UpdateBegin`. Không bao giờ ghi khóa riêng vào nhật ký/gói tin.
    pub(super) update_signing_key: qlpm_common::update::UpdateSigningKey,
    pub(super) exam: std::sync::Arc<crate::exam::ExamManager>,
    /// Lease khóa kiểm tra theo (tên phòng, machine_id) — cùng cách
    /// khóa với `station_lock_states` — sống qua ngắt kết nối của máy
    /// học sinh; nạp lười từ `data_dir/exam_lock_leases.tsv` lần đầu
    /// dùng sau khi máy giáo viên khởi động (`exam_lock_leases_loaded`).
    /// Khóa theo phòng để máy phòng khác trùng mã (MAY01) không nhận
    /// nhầm lease/khóa của ca ở phòng cũ, kể cả khi ca đã kết thúc mà
    /// lease chưa hoàn nguyên.
    pub(super) exam_lock_leases: Mutex<BTreeMap<(String, String), ExamLockLease>>,
    pub(super) exam_lock_leases_loaded: AtomicBool,
    /// Tuần tự hóa chuyển phòng với phát đề: ca thi không thể được tạo
    /// gắn phòng cũ trong lúc máy chủ đang chuyển sang phòng mới (và
    /// ngược lại, chuyển phòng không lọt qua khe giữa lúc kiểm tra ca
    /// chưa kết thúc và lúc đổi phòng đang phục vụ).
    pub(super) room_change_mutex: Mutex<()>,
    /// Trạng thái khóa cuối cùng theo (tên phòng, machine_id), sống
    /// qua ngắt kết nối của máy học sinh và khởi động lại máy giáo
    /// viên; nạp lười từ `data_dir/station_lock_states.tsv`. Dùng để
    /// gieo `StationState` khi máy kết nối lại và chụp lease trước ca
    /// cho máy đang ngoại tuyến lúc bắt đầu ca.
    pub(super) station_lock_states: Mutex<BTreeMap<(String, String), StationLockState>>,
    pub(super) station_lock_states_loaded: AtomicBool,
}

#[derive(Debug, Clone)]
pub(super) struct FolderAckInfo {
    pub(super) folder_name: String,
    pub(super) total_files: usize,
    pub(super) is_final: bool,
    pub(super) created: Instant,
}

pub(super) fn record_connection_event(
    shared: &ServerShared,
    peer_addr: &str,
    machine_id: &str,
    accepted: bool,
    reason: &str,
) {
    let id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let mut guard = shared
        .connection_events
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 50 {
        guard.pop_front();
    }
    guard.push_back(ConnectionEvent {
        id,
        peer_addr: peer_addr.to_string(),
        // Untrusted until the proof checks out: strip control characters
        // and cap the length before it reaches the teacher UI log.
        machine_id: clean_display_text(machine_id, 64),
        accepted,
        kind: if accepted {
            "accepted".into()
        } else {
            "rejected".into()
        },
        reason: reason.to_string(),
    });
}

pub(super) fn record_connection_event_kind(
    shared: &ServerShared,
    peer_addr: &str,
    machine_id: &str,
    kind: &str,
    reason: &str,
) {
    let id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let mut guard = shared
        .connection_events
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 50 {
        guard.pop_front();
    }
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

pub(super) fn push_classroom_log(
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
    acks.push((
        room_generation,
        machine_id.to_string(),
        request_id,
        ok,
        summary,
    ));
}

/// Routine screenshot/stream/remote-input acknowledgments must not flood
/// the classroom log: the keepalive RequestThumb alone acks every ~10 s
/// per station, and remote mouse moves ack continuously. Only successful
/// routine acks are filtered — failures/warnings always reach the log,
/// and `last_ack` on the station is still updated by the caller. The same
/// filter guards the persistent activity log (see `records`).

pub(super) fn apply_student_event(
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
                    format!(
                        "⚠ Tin nhắn học sinh{who} bị bỏ qua vì giao tiếp đang tắt cho máy này."
                    ),
                    "message-blocked",
                ));
            }
            st.student_message = text.to_string();
            if text.is_empty() {
                None
            } else {
                Some((
                    true,
                    format!("💬 Tin nhắn học sinh{who}: {text}"),
                    "message",
                ))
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

pub(super) fn active_room_snapshot(shared: &ServerShared) -> ActiveRoom {
    shared
        .active_room
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[cfg(test)]
mod exam_lock_lease_tests {
    use super::ExamLockLease;

    #[test]
    fn restore_only_applied_part_and_keeps_preexisting_locks() {
        // Trước ca: Internet đã khóa tay, USB mở, app mở. Ca thi khóa
        // cả ba. Hoàn nguyên phải giữ Internet khóa, mở USB/app.
        let lease =
            ExamLockLease::capture_or_extend(None, "s1", (true, false, false), (true, true, true));
        assert_eq!(lease.restore_plan(), (Some(true), Some(false), Some(false)));
        // Ca lý thuyết không thực hành: chỉ khóa Internet + ứng dụng,
        // không chạm USB dù USB đang khóa từ trước.
        let theory =
            ExamLockLease::capture_or_extend(None, "s2", (false, true, true), (true, false, true));
        assert_eq!(theory.restore_plan(), (Some(false), None, Some(true)));
    }

    #[test]
    fn recapture_same_or_next_session_never_overwrites_pre_state() {
        let lease = ExamLockLease::capture_or_extend(
            None,
            "s1",
            (false, false, true),
            (true, false, false),
        );
        // Kết nối lại giữa ca: trạng thái hiện tại đang khóa (true) bị
        // chụp lại thì không được thành "trước ca"; phần áp dụng hợp thêm USB.
        let lease = ExamLockLease::capture_or_extend(
            Some(lease),
            "s1",
            (true, true, true),
            (false, true, false),
        );
        assert_eq!(
            lease.restore_plan(),
            (Some(false), Some(false), None),
            "pre-state sớm nhất phải giữ nguyên, applied hợp cả hai lần"
        );
        // Ca sau bắt đầu khi lease cũ chưa hoàn nguyên (máy ngoại
        // tuyến lúc kết thúc): vẫn giữ pre-state của ca đầu.
        let lease = ExamLockLease::capture_or_extend(
            Some(lease),
            "s2",
            (true, true, true),
            (true, true, true),
        );
        assert_eq!(lease.session_id, "s2");
        assert_eq!(lease.restore_plan(), (Some(false), Some(false), Some(true)));
    }
}
