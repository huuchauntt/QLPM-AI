//! Thread-safe multi-client LAN TCP Server & UDP Auto-Discovery Beacon for QLPM-AI v1.1.
//!
//! Handles concurrent Student Agent connections, challenge-response handshake with encrypted session, live heartbeats,
//! screen thumbnail caching, safe homework file collection with path-traversal protection,
//! action acknowledgments, and automatic SafeGuard CSV violation logging.

use crate::violation_log;
use qlpm_common::crypto::{ct_eq, hex_decode, hex_encode, random_bytes};
use qlpm_common::discovery::{broadcast_targets, encode_room_announcement, is_discovery_probe, TeacherBeacon};
use qlpm_common::protocol::{
    clean_display_text, sanitize_limited_text, validate_machine_id, write_frame,
    SafetyViolationEvent, ViolationCategory, MAX_FRAME_BYTES,
};
use qlpm_common::wire::{agent_proof, teacher_proof, AgentPacket, SecureSession, TeacherPacket};
use std::collections::{BTreeMap, VecDeque};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedStationSnapshot {
    pub machine_id: String,
    pub hostname: String,
    pub student_name: String,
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
}

struct StationState {
    conn_id: u64,
    /// Room generation this station authenticated under. A room switch
    /// bumps the generation and disconnects every older station.
    room_generation: u64,
    machine_id: String,
    hostname: String,
    student_name: String,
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
    global_acks: Mutex<Vec<(String, u64, bool, String)>>,
    recent_violations: Mutex<Vec<SafetyViolationEvent>>,
    connection_events: Mutex<VecDeque<ConnectionEvent>>,
    probe_seen: Mutex<BTreeMap<String, Instant>>,
    log_mutex: Mutex<()>,
    layout_mutex: Mutex<()>,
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

        let shared = Arc::new(ServerShared {
            bound_tcp_port,
            active_room: RwLock::new(ActiveRoom {
                name: if room_name.trim().is_empty() { "Phòng Tin học".to_string() } else { room_name.trim().to_string() },
                derived_key: room_secret,
                generation: 1,
            }),
            active_connections: AtomicUsize::new(0),
            data_dir,
            shutdown: AtomicBool::new(false),
            next_conn_id: AtomicU64::new(1),
            stations: Mutex::new(BTreeMap::new()),
            global_acks: Mutex::new(Vec::new()),
            recent_violations: Mutex::new(Vec::new()),
            connection_events: Mutex::new(VecDeque::new()),
            probe_seen: Mutex::new(BTreeMap::new()),
            log_mutex: Mutex::new(()),
            layout_mutex: Mutex::new(()),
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
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .values()
            .filter(|st| st.ready)
            .map(StationState::snapshot)
            .collect()
    }

    pub fn latest_thumb(&self, machine_id: &str) -> Option<Vec<u8>> {
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .and_then(|st| st.latest_thumb.as_ref().map(|(_, b)| b.clone()))
    }

    pub fn latest_thumb_with_format(&self, machine_id: &str) -> Option<(String, Vec<u8>)> {
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .and_then(|st| st.latest_thumb.clone())
    }

    pub fn recent_acks(&self) -> Vec<(String, u64, bool, String)> {
        let guard = self
            .shared
            .global_acks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.clone()
    }

    pub fn connection_events(&self) -> Vec<ConnectionEvent> {
        let guard = self.shared.connection_events.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().cloned().collect()
    }

    pub fn recent_violations(&self) -> Vec<SafetyViolationEvent> {
        let guard = self
            .shared
            .recent_violations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.clone()
    }

    pub fn load_layout_json(&self) -> Option<String> {
        let _guard = self
            .shared
            .layout_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let path = self.shared.data_dir.join("room_layout.json");
        fs::read_to_string(path).ok()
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
        fs::create_dir_all(&self.shared.data_dir)
            .map_err(|e| format!("Không tạo được thư mục dữ liệu: {e}"))?;
        let tmp_path = self.shared.data_dir.join("room_layout.json.tmp");
        let dest_path = self.shared.data_dir.join("room_layout.json");
        fs::write(&tmp_path, trimmed.as_bytes())
            .map_err(|e| format!("Không ghi được tệp tạm sơ đồ: {e}"))?;
        fs::rename(&tmp_path, &dest_path)
            .map_err(|e| format!("Không lưu được room_layout.json: {e}"))?;
        Ok(())
    }

    pub fn send_to_station(&self, machine_id: &str, packet: &TeacherPacket) -> Result<(), String> {
        let writer = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .get(machine_id)
                .filter(|st| st.ready)
                .map(|st| Arc::clone(&st.writer))
                .ok_or_else(|| format!("Máy trạm '{machine_id}' không đang kết nối"))?
        };
        write_teacher_packet(&writer, packet)
    }

    pub fn send_to_all(&self, packet: &TeacherPacket) -> Result<usize, String> {
        let targets: Vec<(String, Arc<Mutex<StationWriter>>)> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .filter(|(_, st)| st.ready)
                .map(|(id, st)| (id.clone(), Arc::clone(&st.writer)))
                .collect()
        };

        if targets.is_empty() {
            return Ok(0);
        }

        let mut sent = 0usize;
        let mut errors = Vec::new();
        for (id, writer) in targets {
            match write_teacher_packet(&writer, packet) {
                Ok(()) => sent += 1,
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }

        if sent == 0 && !errors.is_empty() {
            Err(format!("Không gửi được gói tin tới máy nào: {}", errors.join("; ")))
        } else {
            Ok(sent)
        }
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

fn write_teacher_packet(
    writer: &Arc<Mutex<StationWriter>>,
    packet: &TeacherPacket,
) -> Result<(), String> {
    let mut guard = writer
        .lock()
        .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
    let sealed = guard.session.seal(&packet.encode());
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
                    room_generation: room.generation,
                    machine_id: machine_id.clone(),
                    hostname,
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
    // Only now may commands be dispatched to this station (Welcome is first).
    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get_mut(&machine_id) {
            if st.conn_id == conn_id {
                st.ready = true;
            }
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
                relative_path,
                data,
                ..
            } => {
                if let Ok(saved_path) =
                    save_collected_file(&shared.data_dir, &machine_id, &relative_path, &data)
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id && st.collected_files.len() < 1_000 {
                            st.collected_files
                                .push(saved_path.to_string_lossy().into_owned());
                        }
                    }
                }
            }
            AgentPacket::ActionAck {
                request_id,
                ok,
                summary,
            } => {
                let summary = clean_display_text(&summary, 512);
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.last_ack = Some((request_id, ok, summary.clone()));
                        }
                    }
                }
                {
                    let mut acks = shared.global_acks.lock().unwrap_or_else(|e| e.into_inner());
                    if acks.len() >= MAX_GLOBAL_ACKS {
                        acks.remove(0);
                    }
                    acks.push((machine_id.clone(), request_id, ok, summary));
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
                {
                    let mut vlist = shared
                        .recent_violations
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if vlist.len() >= MAX_RECENT_VIOLATIONS {
                        vlist.remove(0);
                    }
                    vlist.push(event.clone());
                }
                let _log_guard = shared.log_mutex.lock().unwrap_or_else(|e| e.into_inner());
                let _ = violation_log::append_violation_csv(
                    &shared.data_dir.join("logs"),
                    "live",
                    &event,
                );
            }
            AgentPacket::StudentCheckIn {
                student_name,
                class_name,
            } => {
                let (Some(student_name), Some(class_name)) = (
                    sanitize_limited_text(&student_name, 128),
                    sanitize_limited_text(&class_name, 128),
                ) else {
                    continue;
                };
                let display_name = if class_name.is_empty() {
                    student_name
                } else {
                    format!("{student_name} ({class_name})")
                };
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id && !display_name.is_empty() {
                            st.student_name = display_name.clone();
                        }
                    }
                }
                if !display_name.is_empty() {
                    let mut acks = shared.global_acks.lock().unwrap_or_else(|e| e.into_inner());
                    if acks.len() >= MAX_GLOBAL_ACKS {
                        acks.remove(0);
                    }
                    acks.push((
                        machine_id.clone(),
                        0,
                        true,
                        format!("Điểm danh: {display_name}"),
                    ));
                }
            }
        }
    }

    // Remove station only if this connection is still the active one.
    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get(&machine_id) {
            if st.conn_id == conn_id {
                guard.remove(&machine_id);
            }
        }
    }
    eprintln!("[QLPM-AI] Máy học sinh '{machine_id}' ({peer_addr}) đã ngắt kết nối: {disconnect_reason}.");
    record_connection_event_kind(&shared, &peer_addr, &machine_id, "disconnected",
        &format!("Máy đã ngắt kết nối: {disconnect_reason}."));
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

/// Sanitize a machine ID so it can safely be used as a single directory component under `ThuBai/`.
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
    no_traversal
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string()
}

fn save_collected_file(
    data_dir: &PathBuf,
    machine_id: &str,
    relative_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let safe_machine = sanitize_machine_dir(machine_id);
    let safe_file = sanitize_basename(relative_path);
    let dest_dir = data_dir.join("ThuBai").join(&safe_machine);
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Không tạo được thư mục thu bài '{}': {e}", dest_dir.display()))?;

    let dest_path = dest_dir.join(&safe_file);
    if dest_path.parent() != Some(dest_dir.as_path()) {
        return Err("Đường dẫn tệp thu bài không hợp lệ".to_string());
    }
    fs::write(&dest_path, data)
        .map_err(|e| format!("Không ghi được tệp thu bài '{}': {e}", dest_path.display()))?;
    Ok(dest_path)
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

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::protocol::{read_frame, write_frame};

    const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

    fn temp_data_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("qlpm_lan_server_{tag}_{nanos}"))
    }

    fn wait_until<F: Fn() -> bool>(timeout_ms: u64, cond: F) -> bool {
        let steps = (timeout_ms / 10).max(1);
        for _ in 0..steps {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    /// Perform the full challenge-response handshake as an agent.
    /// Returns the socket and the agent-side encrypted session.
    fn connect_agent(
        port: u16,
        secret: &str,
        machine_id: &str,
        student_name: &str,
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
        AgentPacket::Hello {
            machine_id: machine_id.into(),
            hostname: format!("PC-{machine_id}"),
            student_name: student_name.into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(secret, &agent_nonce, &server_nonce, machine_id),
        }
        .write_to(&mut stream)
        .unwrap();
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
        let frame = read_frame(stream).unwrap();
        let pt = session.open(&frame).unwrap();
        TeacherPacket::decode(&pt).unwrap()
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

        let expected_file = dir.join("ThuBai").join("MAY04").join("BaiLam_Huy.docx");
        assert!(expected_file.exists());
        assert_eq!(fs::read(&expected_file).unwrap(), file_payload);
        let csv_path = dir.join("logs").join("violations_live.csv");
        assert!(csv_path.exists());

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
        let mut one = [0u8; 1];
        assert!(
            matches!(old_client.read(&mut one), Ok(0) | Err(_)),
            "old-room station socket must be closed by the switch"
        );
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
}
