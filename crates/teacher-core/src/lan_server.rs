//! Thread-safe multi-client LAN TCP Server & UDP Auto-Discovery Beacon for QLPM-AI v1.1.
//!
//! Handles concurrent Student Agent connections, room-key handshake, live heartbeats,
//! screen thumbnail caching, safe homework file collection with path-traversal protection,
//! action acknowledgments, and automatic SafeGuard CSV violation logging.

use crate::violation_log;
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{SafetyViolationEvent, ViolationCategory};
use qlpm_common::wire::{AgentPacket, TeacherPacket};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_GLOBAL_ACKS: usize = 1_000;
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
    writer: Arc<Mutex<TcpStream>>,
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

struct ServerShared {
    bound_tcp_port: u16,
    room_key: String,
    data_dir: PathBuf,
    shutdown: AtomicBool,
    next_conn_id: AtomicU64,
    stations: Mutex<BTreeMap<String, StationState>>,
    global_acks: Mutex<Vec<(String, u64, bool, String)>>,
    recent_violations: Mutex<Vec<SafetyViolationEvent>>,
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
        room_key: String,
        data_dir: PathBuf,
    ) -> Result<TeacherServerHandle, String> {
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
            room_key,
            data_dir,
            shutdown: AtomicBool::new(false),
            next_conn_id: AtomicU64::new(1),
            stations: Mutex::new(BTreeMap::new()),
            global_acks: Mutex::new(Vec::new()),
            recent_violations: Mutex::new(Vec::new()),
            log_mutex: Mutex::new(()),
            layout_mutex: Mutex::new(()),
        });

        // Optional UDP broadcast discovery beacon
        if udp_port > 0 {
            let beacon_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("qlpm-udp-beacon".to_string())
                .spawn(move || run_udp_beacon(beacon_shared, udp_port))
                .map_err(|e| format!("Không khởi chạy được luồng UDP beacon: {e}"))?;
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
    pub fn bound_tcp_port(&self) -> u16 {
        self.shared.bound_tcp_port
    }

    pub fn room_key(&self) -> &str {
        &self.shared.room_key
    }

    pub fn connected_stations(&self) -> Vec<ConnectedStationSnapshot> {
        let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard.values().map(StationState::snapshot).collect()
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
                .map(|st| Arc::clone(&st.writer))
                .ok_or_else(|| format!("Máy trạm '{machine_id}' không đang kết nối"))?
        };
        write_teacher_packet(&writer, packet)
    }

    pub fn send_to_all(&self, packet: &TeacherPacket) -> Result<usize, String> {
        let targets: Vec<(String, Arc<Mutex<TcpStream>>)> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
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
        let writers: Vec<Arc<Mutex<TcpStream>>> = {
            let guard = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard.values().map(|st| Arc::clone(&st.writer)).collect()
        };
        for writer in writers {
            if let Ok(stream) = writer.lock() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

fn write_teacher_packet(writer: &Arc<Mutex<TcpStream>>, packet: &TeacherPacket) -> Result<(), String> {
    let mut stream = writer
        .lock()
        .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
    packet.write_to(&mut *stream)?;
    stream
        .flush()
        .map_err(|e| format!("Lỗi flush gói tin TCP: {e}"))?;
    Ok(())
}

fn run_udp_beacon(shared: Arc<ServerShared>, udp_port: u16) {
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = socket.set_broadcast(true);
    let target = format!("255.255.255.255:{udp_port}");
    let beacon = TeacherBeacon {
        room_key: shared.room_key.clone(),
        tcp_port: shared.bound_tcp_port,
        teacher_label: "QLPM-AI Teacher".to_string(),
    };
    let payload = beacon.encode();

    while !shared.shutdown.load(Ordering::SeqCst) {
        let _ = socket.send_to(payload.as_bytes(), &target);
        for _ in 0..10 {
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn run_accept_loop(listener: TcpListener, shared: Arc<ServerShared>) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                let client_shared = Arc::clone(&shared);
                let _ = thread::Builder::new()
                    .name("qlpm-student-conn".to_string())
                    .spawn(move || handle_client(stream, client_shared));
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

fn handle_client(mut stream: TcpStream, shared: Arc<ServerShared>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));

    let peer_addr = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut writer_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };

    // Initial handshake MUST be AgentPacket::Hello
    let hello = match AgentPacket::read_from(&mut stream) {
        Ok(AgentPacket::Hello {
            room_key,
            machine_id,
            hostname,
            student_name,
            mac_address,
        }) => (room_key, machine_id, hostname, student_name, mac_address),
        _ => {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
    };

    let (room_key, machine_id, hostname, student_name, mac_address) = hello;

    if room_key != shared.room_key {
        let reject = TeacherPacket::Welcome {
            accepted: false,
            message: "Từ chối kết nối: sai mã phòng (room_key không khớp).".to_string(),
            thumb_interval_ms: 0,
        };
        let _ = reject.write_to(&mut writer_stream);
        let _ = writer_stream.flush();
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }

    let welcome = TeacherPacket::Welcome {
        accepted: true,
        message: "Chào mừng kết nối QLPM-AI v1.1".to_string(),
        thumb_interval_ms: 2500,
    };
    if welcome.write_to(&mut writer_stream).is_err() || writer_stream.flush().is_err() {
        return;
    }

    // Clear handshake timeout so idle connected stations stay alive until disconnect or server shutdown
    let _ = stream.set_read_timeout(None);

    let conn_id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let writer = Arc::new(Mutex::new(writer_stream));

    let prev_writer = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .insert(
                machine_id.clone(),
                StationState {
                    conn_id,
                    machine_id: machine_id.clone(),
                    hostname,
                    student_name,
                    mac_address,
                    peer_addr,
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
                    writer: Arc::clone(&writer),
                },
            )
            .map(|old| old.writer)
    };

    // If same machine_id reconnected, cleanly shut down stale socket
    if let Some(old_writer) = prev_writer {
        if let Ok(old_stream) = old_writer.lock() {
            let _ = old_stream.shutdown(Shutdown::Both);
        }
    }

    // Main packet receive loop
    while !shared.shutdown.load(Ordering::SeqCst) {
        let packet = match AgentPacket::read_from(&mut stream) {
            Ok(pkt) => pkt,
            Err(_) => break,
        };

        match packet {
            AgentPacket::Hello {
                hostname,
                student_name,
                mac_address,
                ..
            } => {
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(st) = guard.get_mut(&machine_id) {
                    if st.conn_id == conn_id {
                        st.hostname = hostname;
                        st.student_name = student_name;
                        st.mac_address = mac_address;
                    }
                }
            }
            AgentPacket::Heartbeat {
                active_app,
                window_title,
                cpu_pct,
                ram_pct,
                locked,
                running_apps,
            } => {
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(st) = guard.get_mut(&machine_id) {
                    if st.conn_id == conn_id {
                        st.active_app = active_app;
                        st.window_title = window_title;
                        st.cpu_pct = cpu_pct;
                        st.ram_pct = ram_pct;
                        st.locked = locked;
                        st.running_apps = running_apps;
                    }
                }
            }
            AgentPacket::ScreenThumb {
                format,
                image_bytes,
                ..
            } => {
                let fmt = if format.trim().is_empty() {
                    "bmp".to_string()
                } else {
                    format.trim().to_ascii_lowercase()
                };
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
                if let Ok(saved_path) = save_collected_file(&shared.data_dir, &machine_id, &relative_path, &data) {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.collected_files.push(saved_path.to_string_lossy().into_owned());
                        }
                    }
                }
            }
            AgentPacket::ActionAck {
                request_id,
                ok,
                summary,
            } => {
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
                    matched_rule,
                    detail,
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
                let _ = violation_log::append_violation_csv(&shared.data_dir.join("logs"), "live", &event);
            }
            AgentPacket::StudentCheckIn {
                student_name,
                class_name,
            } => {
                let display_name = if class_name.trim().is_empty() {
                    student_name.trim().to_string()
                } else {
                    format!("{} ({})", student_name.trim(), class_name.trim())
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

    // Remove station only if this connection is still the active one
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = guard.get(&machine_id) {
        if st.conn_id == conn_id {
            guard.remove(&machine_id);
        }
    }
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

    #[test]
    fn tcp_bind_hello_welcome_and_wrong_room_key_rejection() {
        let dir = temp_data_dir("handshake");
        let server = TeacherServer::start("127.0.0.1", 0, 0, "phongmay".into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();
        assert!(port > 0);

        // 1. Wrong room_key must be rejected
        let mut bad_client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        AgentPacket::Hello {
            room_key: "sai-phong".into(),
            machine_id: "MAY01".into(),
            hostname: "PC-01".into(),
            student_name: "Nguyễn Văn A".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
        }
        .write_to(&mut bad_client)
        .unwrap();
        bad_client.flush().unwrap();

        let resp = TeacherPacket::read_from(&mut bad_client).unwrap();
        match resp {
            TeacherPacket::Welcome { accepted, .. } => assert!(!accepted),
            other => panic!("Expected Welcome(false), got {other:?}"),
        }
        assert!(server.connected_stations().is_empty());

        // 2. Correct room_key must be accepted and registered
        let mut good_client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        AgentPacket::Hello {
            room_key: "phongmay".into(),
            machine_id: "MAY02".into(),
            hostname: "PC-02".into(),
            student_name: "Trần Thị B".into(),
            mac_address: "AA:BB:CC:DD:EE:02".into(),
        }
        .write_to(&mut good_client)
        .unwrap();
        good_client.flush().unwrap();

        let resp2 = TeacherPacket::read_from(&mut good_client).unwrap();
        match resp2 {
            TeacherPacket::Welcome {
                accepted,
                message,
                thumb_interval_ms,
            } => {
                assert!(accepted);
                assert_eq!(message, "Chào mừng kết nối QLPM-AI v1.1");
                assert_eq!(thumb_interval_ms, 2500);
            }
            other => panic!("Expected Welcome(true), got {other:?}"),
        }

        assert!(wait_until(1000, || server.connected_stations().len() == 1));
        let snap = &server.connected_stations()[0];
        assert_eq!(snap.machine_id, "MAY02");
        assert_eq!(snap.student_name, "Trần Thị B");

        // Verify send_to_station delivers TeacherPacket to connected client
        let cmd = TeacherPacket::SetScreenLock {
            request_id: 77,
            locked: true,
            message: "Chú ý nghe giảng".into(),
        };
        server.send_to_station("MAY02", &cmd).unwrap();
        let received = TeacherPacket::read_from(&mut good_client).unwrap();
        assert_eq!(received, cmd);

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn heartbeat_screen_thumb_file_collected_traversal_guard_and_violation_csv() {
        let dir = temp_data_dir("fullflow");
        let server = TeacherServer::start("127.0.0.1", 0, 0, "phong7a".into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        AgentPacket::Hello {
            room_key: "phong7a".into(),
            machine_id: "MAY04".into(),
            hostname: "LAB-PC04".into(),
            student_name: "Phạm Gia Huy".into(),
            mac_address: "00:11:22:33:44:04".into(),
        }
        .write_to(&mut client)
        .unwrap();
        let _ = TeacherPacket::read_from(&mut client).unwrap();

        // Send Heartbeat
        AgentPacket::Heartbeat {
            active_app: "WINWORD.EXE".into(),
            window_title: "BaiTapTin7.docx - Word".into(),
            cpu_pct: 37,
            ram_pct: 64,
            locked: false,
            running_apps: vec!["WINWORD.EXE".into(), "chrome.exe".into()],
        }
        .write_to(&mut client)
        .unwrap();

        // Send ScreenThumb
        let bmp_bytes = vec![0x42, 0x4D, 0x36, 0x00, 0x00, 0x00, 0xAB, 0xCD];
        AgentPacket::ScreenThumb {
            width: 160,
            height: 90,
            format: "bmp".into(),
            image_bytes: bmp_bytes.clone(),
        }
        .write_to(&mut client)
        .unwrap();

        // Send FileCollected with malicious traversal path
        let file_payload = b"PK\x03\x04REAL_STUDENT_DOCX_DATA".to_vec();
        AgentPacket::FileCollected {
            request_id: 10,
            relative_path: "../../etc/../../BaiLam_Huy.docx".into(),
            data: file_payload.clone(),
        }
        .write_to(&mut client)
        .unwrap();

        // Send ActionAck
        AgentPacket::ActionAck {
            request_id: 10,
            ok: true,
            summary: "Đã gửi 1 tệp bài làm".into(),
        }
        .write_to(&mut client)
        .unwrap();

        // Send SafetyViolation
        AgentPacket::SafetyViolation {
            category_code: 3,
            matched_rule: "robloxplayerbeta.exe".into(),
            detail: "Phát hiện Roblox -> Tự đóng và khóa máy".into(),
            auto_locked: true,
        }
        .write_to(&mut client)
        .unwrap();
        client.flush().unwrap();

        assert!(wait_until(1500, || {
            server
                .connected_stations()
                .first()
                .is_some_and(|s| s.violations_count == 1 && !s.collected_files.is_empty() && s.has_thumb)
        }));

        let snap = &server.connected_stations()[0];
        assert_eq!(snap.active_app, "WINWORD.EXE");
        assert_eq!(snap.window_title, "BaiTapTin7.docx - Word");
        assert_eq!(snap.cpu_pct, 37);
        assert_eq!(snap.ram_pct, 64);
        assert!(snap.locked); // auto_locked flipped locked = true
        assert_eq!(snap.running_apps, vec!["WINWORD.EXE", "chrome.exe"]);
        assert!(snap.has_thumb);
        assert_eq!(snap.thumb_size, bmp_bytes.len());
        assert_eq!(server.latest_thumb("MAY04"), Some(bmp_bytes));
        assert_eq!(
            snap.last_ack,
            Some((10, true, "Đã gửi 1 tệp bài làm".to_string()))
        );
        assert_eq!(server.recent_acks().len(), 1);

        // Verify collected file was written strictly under data_dir/ThuBai/MAY04/BaiLam_Huy.docx
        let expected_file = dir.join("ThuBai").join("MAY04").join("BaiLam_Huy.docx");
        assert!(expected_file.exists(), "Expected file at {}", expected_file.display());
        assert_eq!(fs::read(&expected_file).unwrap(), file_payload);

        // Verify SafetyViolation CSV was written with UTF-8 BOM
        let csv_path = dir.join("logs").join("violations_live.csv");
        assert!(csv_path.exists(), "Expected CSV at {}", csv_path.display());
        let csv_bytes = fs::read(&csv_path).unwrap();
        assert_eq!(&csv_bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let csv_text = String::from_utf8(csv_bytes[3..].to_vec()).unwrap();
        assert!(csv_text.contains("MAY04"));
        assert!(csv_text.contains("Phạm Gia Huy"));
        assert!(csv_text.contains("robloxplayerbeta.exe"));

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
        let server = TeacherServer::start("127.0.0.1", 0, 0, "phong1".into(), dir.clone()).unwrap();
        let port = server.bound_tcp_port();

        let mut c1 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut c2 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        for (c, id) in [(&mut c1, "MAY01"), (&mut c2, "MAY02")] {
            AgentPacket::Hello {
                room_key: "phong1".into(),
                machine_id: id.into(),
                hostname: format!("PC-{id}"),
                student_name: format!("HS {id}"),
                mac_address: "AA:BB:CC:DD:EE:FF".into(),
            }
            .write_to(c)
            .unwrap();
            let _ = TeacherPacket::read_from(c).unwrap();
        }
        assert!(wait_until(1000, || server.connected_stations().len() == 2));

        let pkt = TeacherPacket::CloseAllStudentApps {
            request_id: 55,
            extra_preserve: vec![],
            force: true,
        };
        assert_eq!(server.send_to_all(&pkt).unwrap(), 2);
        assert_eq!(TeacherPacket::read_from(&mut c1).unwrap(), pkt);
        assert_eq!(TeacherPacket::read_from(&mut c2).unwrap(), pkt);

        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
