//! LAN UDP auto-discovery beacon v2 for QLPM-AI.
//!
//! The beacon is HMAC-signed with the room secret and never contains the
//! secret itself: `QLPM-AI-TEACHER-V2|room_tag|port|ts|nonce|label|sig` where
//! `room_tag = hex(HMAC(secret, "qlpm-room-tag"))[..32]` lets an agent check
//! the beacon belongs to its room, and `sig` is the HMAC of everything before
//! the final `|`. Agents must verify the signature, the room tag and that the
//! timestamp is fresh (|now - ts| <= 180s) before trusting the source address.

use crate::crypto::{ct_eq, hex_decode, hex_encode, hmac_sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_TCP_PORT: u16 = 45450;
pub const DEFAULT_UDP_DISCOVERY_PORT: u16 = 45451;
pub const BEACON_PREFIX: &str = "QLPM-AI-TEACHER-V2";
pub const BEACON_MAX_AGE_SECS: u64 = 180;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherBeacon {
    pub tcp_port: u16,
    pub teacher_label: String,
    pub timestamp: u64,
    pub nonce_hex: String,
}

fn room_tag(secret: &str) -> String {
    hex_encode(&hmac_sha256(secret.as_bytes(), b"qlpm-room-tag"))[..32].to_string()
}

fn sanitize_label(label: &str) -> String {
    label
        .chars()
        .map(|c| {
            if c == '|' || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .take(128)
        .collect::<String>()
        .trim()
        .to_string()
}

impl TeacherBeacon {
    /// Encode and sign this beacon with the room secret. The secret itself is
    /// never included in the output.
    pub fn encode_with_secret(&self, secret: &str) -> String {
        let nonce: String = self
            .nonce_hex
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        let body = format!(
            "{BEACON_PREFIX}|{}|{}|{}|{}|{}",
            room_tag(secret),
            self.tcp_port,
            self.timestamp,
            nonce,
            sanitize_label(&self.teacher_label)
        );
        let sig = hex_encode(&hmac_sha256(secret.as_bytes(), body.as_bytes()));
        format!("{body}|{sig}")
    }

    /// Parse and verify a beacon: signature (constant-time), room tag and
    /// timestamp freshness (|now - ts| <= 180s) must all check out.
    pub fn decode_and_verify(raw: &str, secret: &str) -> Option<Self> {
        let raw = raw.trim();
        let (body, sig) = raw.rsplit_once('|')?;
        let expected_sig = hex_encode(&hmac_sha256(secret.as_bytes(), body.as_bytes()));
        if !ct_eq(sig.as_bytes(), expected_sig.as_bytes()) {
            return None;
        }
        let parts: Vec<&str> = body.split('|').collect();
        if parts.len() != 6 || parts[0] != BEACON_PREFIX {
            return None;
        }
        if !ct_eq(parts[1].as_bytes(), room_tag(secret).as_bytes()) {
            return None;
        }
        let tcp_port = parts[2].parse::<u16>().ok()?;
        if tcp_port == 0 {
            return None;
        }
        let timestamp = parts[3].parse::<u64>().ok()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        if now.abs_diff(timestamp) > BEACON_MAX_AGE_SECS {
            return None;
        }
        let nonce = hex_decode(parts[4])?;
        if nonce.len() < 8 || nonce.len() > 64 {
            return None;
        }
        Some(Self {
            tcp_port,
            teacher_label: sanitize_label(parts[5]),
            timestamp,
            nonce_hex: parts[4].to_ascii_lowercase(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_bytes;

    const SECRET: &str = "test-room-secret-0123456789abcdef";

    fn fresh_beacon() -> TeacherBeacon {
        TeacherBeacon {
            tcp_port: DEFAULT_TCP_PORT,
            teacher_label: "Phòng Tin học 01".to_string(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            nonce_hex: hex_encode(&random_bytes(16)),
        }
    }

    #[test]
    fn beacon_v2_roundtrip_and_no_secret_leak() {
        let b = fresh_beacon();
        let encoded = b.encode_with_secret(SECRET);
        assert!(encoded.starts_with("QLPM-AI-TEACHER-V2|"));
        assert!(!encoded.contains(SECRET));
        assert_eq!(TeacherBeacon::decode_and_verify(&encoded, SECRET), Some(b));
    }

    #[test]
    fn beacon_rejects_wrong_secret_tamper_and_stale() {
        let b = fresh_beacon();
        let encoded = b.encode_with_secret(SECRET);
        assert_eq!(
            TeacherBeacon::decode_and_verify(&encoded, "another-secret-0123456789abcdef"),
            None
        );
        let tampered = encoded.replacen("|45450|", "|45451|", 1);
        assert_eq!(TeacherBeacon::decode_and_verify(&tampered, SECRET), None);
        assert_eq!(
            TeacherBeacon::decode_and_verify("QLPM-AI-TEACHER-V1|phongmay|45450|Label", SECRET),
            None
        );
        let mut stale = fresh_beacon();
        stale.timestamp -= BEACON_MAX_AGE_SECS + 60;
        let stale_encoded = stale.encode_with_secret(SECRET);
        assert_eq!(TeacherBeacon::decode_and_verify(&stale_encoded, SECRET), None);
        let mut future = fresh_beacon();
        future.timestamp += BEACON_MAX_AGE_SECS + 60;
        let future_encoded = future.encode_with_secret(SECRET);
        assert_eq!(TeacherBeacon::decode_and_verify(&future_encoded, SECRET), None);
    }
}
