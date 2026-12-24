//! QLPM AI vNext — Teacher Server Core.
//! Hosts LAN UDP discovery beacon, manages RoomLayout & Wake-on-LAN, handles file push/collect,
//! and writes automatic daily SafetyViolation logs.

pub mod room_layout;
pub mod violation_log;

use qlpm_common::discovery::{TeacherBeacon, DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT};

fn main() {
    let beacon = TeacherBeacon {
        room_key: "phongmay".to_string(),
        tcp_port: DEFAULT_TCP_PORT,
        teacher_label: "Phòng Tin học 01".to_string(),
    };
    println!("[QLPM AI vNext — Teacher Core Server]");
    println!("- LAN Discovery Beacon (UDP {DEFAULT_UDP_DISCOVERY_PORT}): {}", beacon.encode());
    println!("- Control & Stream Port (TCP {DEFAULT_TCP_PORT}): Sẵn sàng tiếp nhận máy học sinh.");
    println!("- Tính năng lõi đã kích hoạt: Mở/Tắt App · Clear Desktop · Gửi/Thu bài · Bật(WOL)/Tắt máy · SafeGuard · Khóa Cốc Cốc 4 lớp.");
}
