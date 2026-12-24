//! LAN UDP Auto-Discovery beacon so Student Agents connect automatically to Teacher on Windows startup.

pub const DEFAULT_TCP_PORT: u16 = 45450;
pub const DEFAULT_UDP_DISCOVERY_PORT: u16 = 45451;
pub const BEACON_PREFIX: &str = "QLPM-AI-TEACHER-V1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherBeacon {
    pub room_key: String,
    pub tcp_port: u16,
    pub teacher_label: String,
}

impl TeacherBeacon {
    pub fn encode(&self) -> String {
        format!(
            "{BEACON_PREFIX}|{}|{}|{}",
            self.room_key.replace('|', "_"),
            self.tcp_port,
            self.teacher_label.replace('|', " ")
        )
    }

    pub fn decode(raw: &str) -> Option<Self> {
        let parts: Vec<&str> = raw.trim().split('|').collect();
        if parts.len() < 4 || parts[0] != BEACON_PREFIX {
            return None;
        }
        let tcp_port = parts[2].parse::<u16>().ok()?;
        Some(Self {
            room_key: parts[1].to_string(),
            tcp_port,
            teacher_label: parts[3..].join(" "),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_roundtrip() {
        let b = TeacherBeacon {
            room_key: "phongmay".to_string(),
            tcp_port: DEFAULT_TCP_PORT,
            teacher_label: "Phòng Tin học 01".to_string(),
        };
        let encoded = b.encode();
        assert_eq!(TeacherBeacon::decode(&encoded), Some(b));
        assert_eq!(TeacherBeacon::decode("INVALID"), None);
    }
}
