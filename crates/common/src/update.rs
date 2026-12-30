//! Manifest cập nhật máy học sinh: phiên bản, SHA-256 và chữ ký HMAC
//! gắn khóa phòng. Đây là xác thực trong phòng học (máy giáo viên đã
//! xác thực phiên AEAD + khóa phòng), không phải chữ ký số Windows.

use crate::crypto::{ct_eq, hex_encode, hmac_sha256, sha256};

pub const UPDATE_MODE_NOW: u8 = 1;
pub const UPDATE_MODE_AFTER_LESSON: u8 = 2;
pub const UPDATE_MODE_ON_RESTART: u8 = 3;

pub const UPDATE_STATE_QUEUED: u8 = 1;
pub const UPDATE_STATE_DOWNLOADING: u8 = 2;
pub const UPDATE_STATE_STAGED: u8 = 3;
pub const UPDATE_STATE_APPLYING: u8 = 4;
pub const UPDATE_STATE_DONE: u8 = 5;
pub const UPDATE_STATE_FAILED: u8 = 6;
pub const UPDATE_STATE_PAUSED: u8 = 7;
pub const UPDATE_STATE_CANCELLED: u8 = 8;
pub const UPDATE_STATE_ROLLED_BACK: u8 = 9;

pub const MAX_UPDATE_BYTES: u64 = 64 * 1024 * 1024;
pub const UPDATE_CHUNK_BYTES: usize = 256 * 1024;

pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').split('.');
    let a: u64 = it.next()?.parse().ok()?;
    let b: u64 = it.next().unwrap_or("0").parse().ok()?;
    let c: u64 = it.next().unwrap_or("0").parse().ok()?;
    if it.next().is_some() { return None; }
    Some((a, b, c))
}

pub fn version_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

pub fn sha256_hex(data: &[u8]) -> String { hex_encode(&sha256(data)) }

fn manifest_msg(version: &str, size: u64, sha_hex: &str) -> Vec<u8> {
    format!("QLPM-AI-UPDATE-v1\n{version}\n{size}\n{}\nMayTram.exe", sha_hex.to_ascii_lowercase()).into_bytes()
}

pub fn sign_manifest(room_key: &str, version: &str, size: u64, sha_hex: &str) -> String {
    hex_encode(&hmac_sha256(room_key.as_bytes(), &manifest_msg(version, size, sha_hex)))
}

pub fn verify_manifest(room_key: &str, version: &str, size: u64, sha_hex: &str, signature: &str) -> bool {
    if parse_version(version).is_none() || size == 0 || size > MAX_UPDATE_BYTES { return false; }
    if sha_hex.len() != 64 || !sha_hex.bytes().all(|b| b.is_ascii_hexdigit()) { return false; }
    let expected = sign_manifest(room_key, version, size, sha_hex);
    ct_eq(expected.as_bytes(), signature.trim().to_ascii_lowercase().as_bytes())
}

pub fn verify_package(room_key: &str, version: &str, data: &[u8], sha_hex: &str, signature: &str) -> Result<(), String> {
    if data.len() < 2 || &data[..2] != b"MZ" {
        return Err("Gói cập nhật không phải chương trình Windows (thiếu dấu MZ)".into());
    }
    if !verify_manifest(room_key, version, data.len() as u64, sha_hex, signature) {
        return Err("Chữ ký gói cập nhật không khớp khóa phòng".into());
    }
    if sha256_hex(data) != sha_hex.to_ascii_lowercase() {
        return Err("Mã kiểm tra SHA-256 của gói cập nhật không khớp".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_compare_and_antidowngrade() {
        assert!(version_newer("1.3.0", "1.2.9"));
        assert!(!version_newer("1.2.0", "1.2.0"));
        assert!(!version_newer("1.1.9", "1.2.0"));
        assert!(!version_newer("abc", "1.2.0"));
    }
    #[test]
    fn manifest_sign_verify_tamper() {
        let data = b"MZ fake agent bytes";
        let sha = sha256_hex(data);
        let sig = sign_manifest("room-key-12345678901234567890", "1.3.0", data.len() as u64, &sha);
        assert!(verify_package("room-key-12345678901234567890", "1.3.0", data, &sha, &sig).is_ok());
        assert!(verify_package("room-key-12345678901234567890", "1.3.0", b"MZ tampered", &sha, &sig).is_err());
        assert!(verify_package("other-room-key-1234567890123", "1.3.0", data, &sha, &sig).is_err());
        assert!(verify_package("room-key-12345678901234567890", "1.2.0", data, &sha, &sig).is_err());
    }
}
