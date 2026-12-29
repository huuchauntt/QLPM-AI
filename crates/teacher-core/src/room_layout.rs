//! Teacher Room Layout & Remote Fleet Manager:
//! - User-configurable rows, custom machine IDs/order, stored MAC addresses for Wake-on-LAN
//! - Even/Odd exam paper assignment based on user's chosen station order
//! - Fleet Wake-on-LAN power-on helper.

use qlpm_common::wol::{build_magic_packet, parse_mac};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationRecord {
    pub uid: String,
    pub label: String,       // User-editable, e.g. "MÁY 01" or "BÀN 1A"
    pub row_name: String,    // User-editable, e.g. "Dãy 1", "Dãy Cửa sổ"
    pub mac_address: String, // Captured automatically during student install for WOL
    pub student_name: String,
}

#[derive(Debug, Clone)]
pub struct RoomLayout {
    pub rows: Vec<String>,
    pub stations: Vec<StationRecord>,
}

impl RoomLayout {
    /// Automatically renumber all stations in user's current row/seat order.
    pub fn renumber(&mut self, prefix: &str, start: usize) {
        let mut ordered_uids = Vec::with_capacity(self.stations.len());
        for r in &self.rows {
            for s in self.stations.iter().filter(|s| &s.row_name == r) {
                ordered_uids.push(s.uid.clone());
            }
        }
        for (idx, uid) in ordered_uids.iter().enumerate() {
            if let Some(st) = self.stations.iter_mut().find(|s| &s.uid == uid) {
                st.label = format!("{prefix}{:02}", start + idx);
            }
        }
    }

    /// Assign Odd/Even exam set deterministically by current seat order (1-based).
    pub fn assign_even_odd_exams<'a>(
        &self,
        odd_file: &'a str,
        even_file: &'a str,
    ) -> Vec<(String, &'a str)> {
        self.stations
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let paper = if (i + 1) % 2 == 1 {
                    odd_file
                } else {
                    even_file
                };
                (s.label.clone(), paper)
            })
            .collect()
    }

    /// Build 102-byte Wake-on-LAN Magic Packets for all selected stations that have a valid MAC.
    pub fn prepare_wol_packets(&self, target_uids: &[String]) -> Vec<(String, [u8; 102])> {
        let mut out = Vec::new();
        for s in &self.stations {
            if !target_uids.is_empty() && !target_uids.contains(&s.uid) {
                continue;
            }
            if let Ok(mac) = parse_mac(&s.mac_address) {
                out.push((s.label.clone(), build_magic_packet(mac)));
            }
        }
        out
    }

    /// Build a fleet-wide broadcast batch to close ALL student apps on every station in the room.
    pub fn dispatch_close_all_apps_all_stations(
        &self,
        extra_preserve: Vec<String>,
        force: bool,
    ) -> Vec<(String, qlpm_common::protocol::ToAgentCommand)> {
        self.stations
            .iter()
            .map(|s| {
                (
                    s.label.clone(),
                    qlpm_common::protocol::ToAgentCommand::CloseAllStudentApps {
                        preserve_processes: extra_preserve.clone(),
                        force,
                    },
                )
            })
            .collect()
    }

    /// Build a fleet-wide broadcast batch to open 1 chosen application on every station in the room.
    pub fn dispatch_launch_app_all_stations(
        &self,
        program: &str,
        args: Vec<String>,
        maximize: bool,
    ) -> Result<Vec<(String, qlpm_common::protocol::ToAgentCommand)>, String> {
        if program.trim().is_empty() {
            return Err("Chưa nhập tên ứng dụng cần mở cho cả phòng.".to_string());
        }
        Ok(self
            .stations
            .iter()
            .map(|s| {
                (
                    s.label.clone(),
                    qlpm_common::protocol::ToAgentCommand::LaunchApp {
                        program: program.trim().to_string(),
                        args: args.clone(),
                        maximize,
                    },
                )
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_rows_renumber_even_odd_and_wol_work() {
        let mut layout = RoomLayout {
            rows: vec!["Dãy Cửa sổ".to_string(), "Dãy Giữa".to_string()],
            stations: vec![
                StationRecord {
                    uid: "u1".into(),
                    label: "PC-X".into(),
                    row_name: "Dãy Giữa".into(),
                    mac_address: "AA:BB:CC:DD:EE:01".into(),
                    student_name: "Minh".into(),
                },
                StationRecord {
                    uid: "u2".into(),
                    label: "PC-Y".into(),
                    row_name: "Dãy Cửa sổ".into(),
                    mac_address: "AA:BB:CC:DD:EE:02".into(),
                    student_name: "Lan".into(),
                },
            ],
        };

        layout.renumber("MÁY ", 1);
        // u2 is in first row ("Dãy Cửa sổ") -> MÁY 01; u1 is in second row -> MÁY 02
        assert_eq!(
            layout
                .stations
                .iter()
                .find(|s| s.uid == "u2")
                .unwrap()
                .label,
            "MÁY 01"
        );
        assert_eq!(
            layout
                .stations
                .iter()
                .find(|s| s.uid == "u1")
                .unwrap()
                .label,
            "MÁY 02"
        );

        let exams = layout.assign_even_odd_exams("De_Le.docx", "De_Chan.docx");
        assert_eq!(exams.len(), 2);
        assert_eq!(exams[0].1, "De_Le.docx");
        assert_eq!(exams[1].1, "De_Chan.docx");

        let wol = layout.prepare_wol_packets(&[]);
        assert_eq!(wol.len(), 2);
        assert_eq!(wol[0].1.len(), 102);

        let close_batch = layout.dispatch_close_all_apps_all_stations(vec![], true);
        assert_eq!(close_batch.len(), 2);

        let launch_batch = layout
            .dispatch_launch_app_all_stations("word", vec![], true)
            .unwrap();
        assert_eq!(launch_batch.len(), 2);
        assert!(layout
            .dispatch_launch_app_all_stations("  ", vec![], false)
            .is_err());
    }
}
