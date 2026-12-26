//! Binary-safe, zero-dependency wire codec for Teacher <-> Student LAN TCP communication.
//! Supports real binary file transfer, real screen thumbnail bytes, remote control, and SafeGuard alerts.

use crate::crypto::{aead_open, aead_seal, hex_encode, hmac_sha256};
use crate::protocol::{read_frame, write_frame};
use std::io::{Read, Write};

pub use crate::protocol::validate_machine_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPacket {
    Hello {
        machine_id: String,
        hostname: String,
        student_name: String,
        mac_address: String,
        agent_nonce: String,
        proof: String,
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
    Challenge {
        server_nonce: String,
    },
    Welcome {
        accepted: bool,
        message: String,
        thumb_interval_ms: u32,
        server_nonce: String,
        proof: String,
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
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            } => {
                let mut e = Enc::new(1);
                e.str(machine_id);
                e.str(hostname);
                e.str(student_name);
                e.str(mac_address);
                e.str(agent_nonce);
                e.str(proof);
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
                machine_id: d.str()?,
                hostname: d.str()?,
                student_name: d.str()?,
                mac_address: d.str()?,
                agent_nonce: d.str()?,
                proof: d.str()?,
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
            Self::Challenge { server_nonce } => {
                let mut e = Enc::new(100);
                e.str(server_nonce);
                e.finish()
            }
            Self::Welcome {
                accepted,
                message,
                thumb_interval_ms,
                server_nonce,
                proof,
            } => {
                let mut e = Enc::new(101);
                e.bool(*accepted);
                e.str(message);
                e.u32(*thumb_interval_ms);
                e.str(server_nonce);
                e.str(proof);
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
            100 => Ok(Self::Challenge {
                server_nonce: d.str()?,
            }),
            101 => Ok(Self::Welcome {
                accepted: d.bool()?,
                message: d.str()?,
                thumb_interval_ms: d.u32()?,
                server_nonce: d.str()?,
                proof: d.str()?,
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


// ---------------------------------------------------------------------------
// Challenge-response proofs and the encrypted session (C1/C3)
// ---------------------------------------------------------------------------

fn proof_with_label(
    label: &str,
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    let msg = format!("{label}|{agent_nonce}|{server_nonce}|{machine_id}");
    hex_encode(&hmac_sha256(secret.as_bytes(), msg.as_bytes()))
}

/// Proof an agent sends in `Hello` to show it knows the room secret, bound to
/// both nonces and its machine_id (anti-replay, anti-impersonation).
pub fn agent_proof(
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    proof_with_label("qlpm-agent-proof", secret, agent_nonce, server_nonce, machine_id)
}

/// Proof the teacher sends in `Welcome` so the agent can verify it is talking
/// to the real teacher (distinct label from the agent proof).
pub fn teacher_proof(
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    proof_with_label(
        "qlpm-teacher-proof",
        secret,
        agent_nonce,
        server_nonce,
        machine_id,
    )
}

fn derive_direction_key(
    secret: &str,
    label: &str,
    agent_nonce: &str,
    server_nonce: &str,
) -> [u8; 32] {
    let msg = format!("{label}|{agent_nonce}|{server_nonce}");
    hmac_sha256(secret.as_bytes(), msg.as_bytes())
}

/// Encrypted, authenticated session after the handshake. Every frame after
/// `Welcome` is sealed with ChaCha20-Poly1305 under a per-direction key
/// derived from the room secret and both handshake nonces. The AEAD nonce is
/// `direction(4 bytes) || counter(u64 BE)`; `open` only accepts the exact next
/// counter, so replayed or reordered frames are rejected.
///
/// Clone the session to split read/write threads: use one clone only for
/// sealing and the other only for opening (each direction has its own key and
/// counter, so the two clones never reuse a nonce).
#[derive(Debug, Clone)]
pub struct SecureSession {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    send_dir: [u8; 4],
    recv_dir: [u8; 4],
    send_counter: u64,
    recv_counter: u64,
}

impl SecureSession {
    pub fn new(secret: &str, agent_nonce: &str, server_nonce: &str, is_teacher: bool) -> Self {
        let t2a = derive_direction_key(secret, "qlpm-key-t2a", agent_nonce, server_nonce);
        let a2t = derive_direction_key(secret, "qlpm-key-a2t", agent_nonce, server_nonce);
        if is_teacher {
            Self {
                send_key: t2a,
                recv_key: a2t,
                send_dir: *b"T2A\0",
                recv_dir: *b"A2T\0",
                send_counter: 0,
                recv_counter: 0,
            }
        } else {
            Self {
                send_key: a2t,
                recv_key: t2a,
                send_dir: *b"A2T\0",
                recv_dir: *b"T2A\0",
                send_counter: 0,
                recv_counter: 0,
            }
        }
    }

    fn nonce_and_aad(dir: &[u8; 4], counter: u64) -> ([u8; 12], Vec<u8>) {
        let mut nonce = [0u8; 12];
        nonce[..4].copy_from_slice(dir);
        nonce[4..].copy_from_slice(&counter.to_be_bytes());
        let mut aad = Vec::with_capacity(24);
        aad.extend_from_slice(b"qlpm-session-v1|");
        aad.extend_from_slice(dir);
        aad.extend_from_slice(&counter.to_be_bytes());
        (nonce, aad)
    }

    /// Seal one plaintext frame. Returns `ciphertext || tag`.
    pub fn seal(&mut self, pt: &[u8]) -> Vec<u8> {
        let counter = self.send_counter;
        self.send_counter = counter
            .checked_add(1)
            .expect("SecureSession send counter overflow: reconnect required");
        let (nonce, aad) = Self::nonce_and_aad(&self.send_dir, counter);
        aead_seal(&self.send_key, &nonce, &aad, pt)
    }

    /// Open one sealed frame. Only the exact next expected counter is
    /// accepted, which rejects replays and out-of-order frames. On failure the
    /// expected counter is left unchanged.
    pub fn open(&mut self, ct: &[u8]) -> Result<Vec<u8>, String> {
        let (nonce, aad) = Self::nonce_and_aad(&self.recv_dir, self.recv_counter);
        let pt = aead_open(&self.recv_key, &nonce, &aad, ct)
            .ok_or_else(|| "Khung mã hóa không xác thực được (sai khóa/phát lại)".to_string())?;
        self.recv_counter = self
            .recv_counter
            .checked_add(1)
            .ok_or_else(|| "SecureSession receive counter overflow".to_string())?;
        Ok(pt)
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

    #[test]
    fn hello_challenge_welcome_roundtrip() {
        let hello = AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "PC-01".into(),
            student_name: "Nguyễn Văn A".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: "00112233445566778899aabbccddeeff".into(),
            proof: "ab".repeat(32),
        };
        assert_eq!(AgentPacket::decode(&hello.encode()).unwrap(), hello);

        let challenge = TeacherPacket::Challenge {
            server_nonce: "ffeeddccbbaa99887766554433221100".into(),
        };
        assert_eq!(TeacherPacket::decode(&challenge.encode()).unwrap(), challenge);

        let welcome = TeacherPacket::Welcome {
            accepted: true,
            message: "OK".into(),
            thumb_interval_ms: 2500,
            server_nonce: "ffeeddccbbaa99887766554433221100".into(),
            proof: "cd".repeat(32),
        };
        assert_eq!(TeacherPacket::decode(&welcome.encode()).unwrap(), welcome);
    }

    #[test]
    fn proofs_are_label_separated_and_bound() {
        let secret = "test-room-secret-0123456789abcdef";
        let a = agent_proof(secret, "aa", "bb", "MAY01");
        let t = teacher_proof(secret, "aa", "bb", "MAY01");
        assert_ne!(a, t);
        assert_eq!(a.len(), 64);
        // Bound to machine_id and both nonces.
        assert_ne!(a, agent_proof(secret, "aa", "bb", "MAY02"));
        assert_ne!(a, agent_proof(secret, "aa", "cc", "MAY01"));
        assert_ne!(a, agent_proof(secret, "dd", "bb", "MAY01"));
        assert_ne!(a, agent_proof("other-secret-0123456789abcdef00", "aa", "bb", "MAY01"));
    }

    #[test]
    fn secure_session_roundtrip_replay_and_tamper() {
        let secret = "test-room-secret-0123456789abcdef";
        let mut teacher = SecureSession::new(secret, "agentnonce", "servernonce", true);
        let mut agent = SecureSession::new(secret, "agentnonce", "servernonce", false);

        // Teacher -> agent, two frames in order.
        let c1 = teacher.seal(b"lock");
        let c2 = teacher.seal(b"unlock");
        // Out-of-order frame must be rejected, then in-order still works.
        assert!(agent.open(&c2).is_err());
        assert_eq!(agent.open(&c1).unwrap(), b"lock");
        // Replay of an already-opened frame must be rejected.
        assert!(agent.open(&c1).is_err());
        assert_eq!(agent.open(&c2).unwrap(), b"unlock");

        // Agent -> teacher.
        let h1 = agent.seal(b"heartbeat");
        assert_eq!(teacher.open(&h1).unwrap(), b"heartbeat");
        assert!(teacher.open(&h1).is_err());

        // Tampered frame and wrong-secret session must fail.
        let c3 = teacher.seal(b"power");
        let mut bad = c3.clone();
        bad[0] ^= 1;
        assert!(agent.open(&bad).is_err());
        assert_eq!(agent.open(&c3).unwrap(), b"power");

        let mut impostor = SecureSession::new("wrong-secret-0123456789abcdef00", "agentnonce", "servernonce", true);
        let forged = impostor.seal(b"lock");
        let mut agent2 = SecureSession::new(secret, "agentnonce", "servernonce", false);
        assert!(agent2.open(&forged).is_err());
    }

    #[test]
    fn secure_session_clone_split_directions() {
        let secret = "test-room-secret-0123456789abcdef";
        let teacher = SecureSession::new(secret, "an", "sn", true);
        let mut teacher_write = teacher.clone();
        let mut teacher_read = teacher;
        let mut agent = SecureSession::new(secret, "an", "sn", false);
        let cmd = teacher_write.seal(b"cmd1");
        assert_eq!(agent.open(&cmd).unwrap(), b"cmd1");
        let ack = agent.seal(b"ack1");
        assert_eq!(teacher_read.open(&ack).unwrap(), b"ack1");
    }
}
