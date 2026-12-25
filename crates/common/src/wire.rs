//! Binary-safe, zero-dependency wire codec for Teacher <-> Student LAN TCP communication.
//! Supports real binary file transfer, real screen thumbnail bytes, remote control, and SafeGuard alerts.

use crate::protocol::{read_frame, write_frame};
use std::io::{Read, Write};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPacket {
    Hello {
        room_key: String,
        machine_id: String,
        hostname: String,
        student_name: String,
        mac_address: String,
    },
    Heartbeat {
        active_app: String,
        window_title: String,
        cpu_pct: u8,
        ram_pct: u8,
        locked: bool,
        running_apps: Vec<String>,
    },
    ScreenThumb {
        width: u16,
        height: u16,
        format: String,
        image_bytes: Vec<u8>,
    },
    FileCollected {
        request_id: u64,
        relative_path: String,
        data: Vec<u8>,
    },
    ActionAck {
        request_id: u64,
        ok: bool,
        summary: String,
    },
    SafetyViolation {
        category_code: u8,
        matched_rule: String,
        detail: String,
        auto_locked: bool,
    },
    StudentCheckIn {
        student_name: String,
        class_name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeacherPacket {
    Welcome {
        accepted: bool,
        message: String,
        thumb_interval_ms: u32,
    },
    RequestThumb {
        request_id: u64,
    },
    LaunchApp {
        request_id: u64,
        program: String,
        args: Vec<String>,
        maximize: bool,
    },
    CloseApp {
        request_id: u64,
        process_name: String,
        force: bool,
    },
    CloseAllStudentApps {
        request_id: u64,
        extra_preserve: Vec<String>,
        force: bool,
    },
    ClearDesktop {
        request_id: u64,
        archive_first: bool,
        preserve_shortcuts: bool,
    },
    PushFile {
        request_id: u64,
        dest_subdir: String,
        filename: String,
        data: Vec<u8>,
    },
    CollectFiles {
        request_id: u64,
        source_dir: String,
        max_bytes: u64,
    },
    Power {
        request_id: u64,
        mode: u8, // 1=Shutdown, 2=Restart, 3=Cancel
        delay_secs: u32,
        reason: String,
    },
    SetHardInternetLock {
        request_id: u64,
        enabled: bool,
        teacher_lan_subnet: String,
    },
    SetScreenLock {
        request_id: u64,
        locked: bool,
        message: String,
    },
    SetStreamMode {
        request_id: u64,
        hd: bool,
        width: u16,
        height: u16,
        interval_ms: u32,
        quality: u8,
    },
    RequestCheckIn {
        request_id: u64,
        prompt: String,
    },
}

struct Enc(Vec<u8>);
impl Enc {
    fn new(tag: u8) -> Self {
        Self(vec![tag])
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.0.push(if v { 1 } else { 0 });
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn vec_str(&mut self, list: &[String]) {
        self.u32(list.len() as u32);
        for s in list {
            self.str(s);
        }
    }
    fn finish(self) -> Vec<u8> {
        self.0
    }
}

struct Dec<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Dec<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos.saturating_add(n) > self.buf.len() {
            return Err("Khung dữ liệu bị cắt cụt (unexpected EOF)".to_string());
        }
        let slice = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, String> {
        Ok(self.u8()? != 0)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let len = self.u32()? as usize;
        Ok(self.take(len)?.to_vec())
    }
    fn str(&mut self) -> Result<String, String> {
        let b = self.bytes()?;
        String::from_utf8(b).map_err(|_| "Chuỗi UTF-8 không hợp lệ trong gói tin".to_string())
    }
    fn vec_str(&mut self) -> Result<Vec<String>, String> {
        let n = self.u32()? as usize;
        if n > 10_000 {
            return Err("Danh sách chuỗi vượt quá giới hạn an toàn".to_string());
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.str()?);
        }
        Ok(out)
    }
}

impl AgentPacket {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Hello {
                room_key,
                machine_id,
                hostname,
                student_name,
                mac_address,
            } => {
                let mut e = Enc::new(1);
                e.str(room_key);
                e.str(machine_id);
                e.str(hostname);
                e.str(student_name);
                e.str(mac_address);
                e.finish()
            }
            Self::Heartbeat {
                active_app,
                window_title,
                cpu_pct,
                ram_pct,
                locked,
                running_apps,
            } => {
                let mut e = Enc::new(2);
                e.str(active_app);
                e.str(window_title);
                e.u8(*cpu_pct);
                e.u8(*ram_pct);
                e.bool(*locked);
                e.vec_str(running_apps);
                e.finish()
            }
            Self::ScreenThumb {
                width,
                height,
                format,
                image_bytes,
            } => {
                let mut e = Enc::new(3);
                e.u16(*width);
                e.u16(*height);
                e.str(format);
                e.bytes(image_bytes);
                e.finish()
            }
            Self::FileCollected {
                request_id,
                relative_path,
                data,
            } => {
                let mut e = Enc::new(4);
                e.u64(*request_id);
                e.str(relative_path);
                e.bytes(data);
                e.finish()
            }
            Self::ActionAck {
                request_id,
                ok,
                summary,
            } => {
                let mut e = Enc::new(5);
                e.u64(*request_id);
                e.bool(*ok);
                e.str(summary);
                e.finish()
            }
            Self::SafetyViolation {
                category_code,
                matched_rule,
                detail,
                auto_locked,
            } => {
                let mut e = Enc::new(6);
                e.u8(*category_code);
                e.str(matched_rule);
                e.str(detail);
                e.bool(*auto_locked);
                e.finish()
            }
            Self::StudentCheckIn {
                student_name,
                class_name,
            } => {
                let mut e = Enc::new(7);
                e.str(student_name);
                e.str(class_name);
                e.finish()
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Dec::new(bytes);
        match d.u8()? {
            1 => Ok(Self::Hello {
                room_key: d.str()?,
                machine_id: d.str()?,
                hostname: d.str()?,
                student_name: d.str()?,
                mac_address: d.str()?,
            }),
            2 => Ok(Self::Heartbeat {
                active_app: d.str()?,
                window_title: d.str()?,
                cpu_pct: d.u8()?,
                ram_pct: d.u8()?,
                locked: d.bool()?,
                running_apps: d.vec_str()?,
            }),
            3 => Ok(Self::ScreenThumb {
                width: d.u16()?,
                height: d.u16()?,
                format: d.str()?,
                image_bytes: d.bytes()?,
            }),
            4 => Ok(Self::FileCollected {
                request_id: d.u64()?,
                relative_path: d.str()?,
                data: d.bytes()?,
            }),
            5 => Ok(Self::ActionAck {
                request_id: d.u64()?,
                ok: d.bool()?,
                summary: d.str()?,
            }),
            6 => Ok(Self::SafetyViolation {
                category_code: d.u8()?,
                matched_rule: d.str()?,
                detail: d.str()?,
                auto_locked: d.bool()?,
            }),
            7 => Ok(Self::StudentCheckIn {
                student_name: d.str()?,
                class_name: d.str()?,
            }),
            tag => Err(format!("Mã gói AgentPacket không hợp lệ: {tag}")),
        }
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<(), String> {
        write_frame(w, &self.encode())
    }

    pub fn read_from<R: Read>(r: &mut R) -> Result<Self, String> {
        let raw = read_frame(r)?;
        Self::decode(&raw)
    }
}

impl TeacherPacket {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Welcome {
                accepted,
                message,
                thumb_interval_ms,
            } => {
                let mut e = Enc::new(101);
                e.bool(*accepted);
                e.str(message);
                e.u32(*thumb_interval_ms);
                e.finish()
            }
            Self::RequestThumb { request_id } => {
                let mut e = Enc::new(102);
                e.u64(*request_id);
                e.finish()
            }
            Self::LaunchApp {
                request_id,
                program,
                args,
                maximize,
            } => {
                let mut e = Enc::new(103);
                e.u64(*request_id);
                e.str(program);
                e.vec_str(args);
                e.bool(*maximize);
                e.finish()
            }
            Self::CloseApp {
                request_id,
                process_name,
                force,
            } => {
                let mut e = Enc::new(104);
                e.u64(*request_id);
                e.str(process_name);
                e.bool(*force);
                e.finish()
            }
            Self::CloseAllStudentApps {
                request_id,
                extra_preserve,
                force,
            } => {
                let mut e = Enc::new(105);
                e.u64(*request_id);
                e.vec_str(extra_preserve);
                e.bool(*force);
                e.finish()
            }
            Self::ClearDesktop {
                request_id,
                archive_first,
                preserve_shortcuts,
            } => {
                let mut e = Enc::new(106);
                e.u64(*request_id);
                e.bool(*archive_first);
                e.bool(*preserve_shortcuts);
                e.finish()
            }
            Self::PushFile {
                request_id,
                dest_subdir,
                filename,
                data,
            } => {
                let mut e = Enc::new(107);
                e.u64(*request_id);
                e.str(dest_subdir);
                e.str(filename);
                e.bytes(data);
                e.finish()
            }
            Self::CollectFiles {
                request_id,
                source_dir,
                max_bytes,
            } => {
                let mut e = Enc::new(108);
                e.u64(*request_id);
                e.str(source_dir);
                e.u64(*max_bytes);
                e.finish()
            }
            Self::Power {
                request_id,
                mode,
                delay_secs,
                reason,
            } => {
                let mut e = Enc::new(109);
                e.u64(*request_id);
                e.u8(*mode);
                e.u32(*delay_secs);
                e.str(reason);
                e.finish()
            }
            Self::SetHardInternetLock {
                request_id,
                enabled,
                teacher_lan_subnet,
            } => {
                let mut e = Enc::new(110);
                e.u64(*request_id);
                e.bool(*enabled);
                e.str(teacher_lan_subnet);
                e.finish()
            }
            Self::SetScreenLock {
                request_id,
                locked,
                message,
            } => {
                let mut e = Enc::new(111);
                e.u64(*request_id);
                e.bool(*locked);
                e.str(message);
                e.finish()
            }
            Self::SetStreamMode {
                request_id,
                hd,
                width,
                height,
                interval_ms,
                quality,
            } => {
                let mut e = Enc::new(112);
                e.u64(*request_id);
                e.bool(*hd);
                e.u16(*width);
                e.u16(*height);
                e.u32(*interval_ms);
                e.u8(*quality);
                e.finish()
            }
            Self::RequestCheckIn { request_id, prompt } => {
                let mut e = Enc::new(113);
                e.u64(*request_id);
                e.str(prompt);
                e.finish()
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Dec::new(bytes);
        match d.u8()? {
            101 => Ok(Self::Welcome {
                accepted: d.bool()?,
                message: d.str()?,
                thumb_interval_ms: d.u32()?,
            }),
            102 => Ok(Self::RequestThumb {
                request_id: d.u64()?,
            }),
            103 => Ok(Self::LaunchApp {
                request_id: d.u64()?,
                program: d.str()?,
                args: d.vec_str()?,
                maximize: d.bool()?,
            }),
            104 => Ok(Self::CloseApp {
                request_id: d.u64()?,
                process_name: d.str()?,
                force: d.bool()?,
            }),
            105 => Ok(Self::CloseAllStudentApps {
                request_id: d.u64()?,
                extra_preserve: d.vec_str()?,
                force: d.bool()?,
            }),
            106 => Ok(Self::ClearDesktop {
                request_id: d.u64()?,
                archive_first: d.bool()?,
                preserve_shortcuts: d.bool()?,
            }),
            107 => Ok(Self::PushFile {
                request_id: d.u64()?,
                dest_subdir: d.str()?,
                filename: d.str()?,
                data: d.bytes()?,
            }),
            108 => Ok(Self::CollectFiles {
                request_id: d.u64()?,
                source_dir: d.str()?,
                max_bytes: d.u64()?,
            }),
            109 => Ok(Self::Power {
                request_id: d.u64()?,
                mode: d.u8()?,
                delay_secs: d.u32()?,
                reason: d.str()?,
            }),
            110 => Ok(Self::SetHardInternetLock {
                request_id: d.u64()?,
                enabled: d.bool()?,
                teacher_lan_subnet: d.str()?,
            }),
            111 => Ok(Self::SetScreenLock {
                request_id: d.u64()?,
                locked: d.bool()?,
                message: d.str()?,
            }),
            112 => Ok(Self::SetStreamMode {
                request_id: d.u64()?,
                hd: d.bool()?,
                width: d.u16()?,
                height: d.u16()?,
                interval_ms: d.u32()?,
                quality: d.u8()?,
            }),
            113 => Ok(Self::RequestCheckIn {
                request_id: d.u64()?,
                prompt: d.str()?,
            }),
            tag => Err(format!("Mã gói TeacherPacket không hợp lệ: {tag}")),
        }
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<(), String> {
        write_frame(w, &self.encode())
    }

    pub fn read_from<R: Read>(r: &mut R) -> Result<Self, String> {
        let raw = read_frame(r)?;
        Self::decode(&raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn agent_and_teacher_packets_roundtrip_binary_and_utf8() {
        let ap = AgentPacket::ScreenThumb {
            width: 320,
            height: 180,
            format: "jpeg".into(),
            image_bytes: vec![0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xD9],
        };
        let mut buf = Vec::new();
        ap.write_to(&mut buf).unwrap();
        let dec = AgentPacket::read_from(&mut Cursor::new(buf)).unwrap();
        assert_eq!(dec, ap);

        let ci = AgentPacket::StudentCheckIn {
            student_name: "Nguyễn Minh Anh".into(),
            class_name: "7A".into(),
        };
        let mut cbuf = Vec::new();
        ci.write_to(&mut cbuf).unwrap();
        assert_eq!(AgentPacket::read_from(&mut Cursor::new(cbuf)).unwrap(), ci);

        let tp = TeacherPacket::PushFile {
            request_id: 99,
            dest_subdir: "BaiTap".into(),
            filename: "Đề_Lẻ_Tin7.docx".into(),
            data: vec![0x50, 0x4B, 0x03, 0x04, 0x99],
        };
        let mut tbuf = Vec::new();
        tp.write_to(&mut tbuf).unwrap();
        let tdec = TeacherPacket::read_from(&mut Cursor::new(tbuf)).unwrap();
        assert_eq!(tdec, tp);

        let sm = TeacherPacket::SetStreamMode {
            request_id: 100,
            hd: true,
            width: 1280,
            height: 720,
            interval_ms: 700,
            quality: 72,
        };
        let mut sbuf = Vec::new();
        sm.write_to(&mut sbuf).unwrap();
        assert_eq!(TeacherPacket::read_from(&mut Cursor::new(sbuf)).unwrap(), sm);

        let rc = TeacherPacket::RequestCheckIn {
            request_id: 101,
            prompt: "Nhập họ tên và lớp".into(),
        };
        let mut rbuf = Vec::new();
        rc.write_to(&mut rbuf).unwrap();
        assert_eq!(TeacherPacket::read_from(&mut Cursor::new(rbuf)).unwrap(), rc);
    }
}
