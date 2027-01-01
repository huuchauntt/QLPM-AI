//! One-time pairing code that lets a student installer fetch the teacher
//! password *hash* (never the plaintext) from the teacher machine, so the
//! teacher no longer types the password twice on every student PC.
//!
//! Flow: the teacher sets the password once in the teacher UI (only its
//! PBKDF2 hash is stored, in `server_data`) and generates a 6-digit pairing
//! code (valid ~10 minutes, single use, few attempts). The installer proves
//! knowledge of the room key *and* the pairing code in one claim packet;
//! the teacher answers with the password hash plus the update-signing
//! *public* key (Ed25519, see `crate::update`) sealed with
//! ChaCha20-Poly1305. The elevated installer pins that public key in the
//! protected install directory; the teacher's private key never leaves
//! the teacher machine. Sealing the public key (instead of sending it in
//! the clear) binds it to this authenticated claim, so a LAN impostor who
//! merely knows the room code cannot substitute its own key during the
//! one manual install that establishes trust.
//!
//! Why PBKDF2 for a 6-digit code: everyone in the room knows the room code,
//! so a plain `HMAC(room_key, code)` proof (or a code sealed under a
//! room-key-derived AEAD key) could be brute-forced offline over the
//! 1,000,000 possible codes by anyone who captured one claim on the LAN.
//! Deriving the claim/seal master key with PBKDF2-HMAC-SHA256 (600k rounds,
//! salt bound to the room key and both handshake nonces) makes that offline
//! search infeasible, while each side pays the derivation only once per
//! claim. The code itself is never sent on the wire, never logged and never
//! stored on disk (teacher keeps it in memory only until used/expired).

use crate::crypto::{aead_open, aead_seal, ct_eq, hex_encode, hmac_sha256, random_bytes, sha256};
use crate::password::pbkdf2_hmac_sha256;
use crate::update::{is_valid_update_public_key_hex, UPDATE_PUBLIC_KEY_FIELD};

/// Digits in a pairing code (shown grouped as `123 456` in the teacher UI).
pub const PAIRING_CODE_DIGITS: usize = 6;
/// How long a generated pairing code stays valid.
pub const PAIRING_CODE_TTL_SECS: u64 = 600;
/// Failed claims allowed before the active code is invalidated.
pub const PAIRING_MAX_ATTEMPTS: u8 = 5;
/// PBKDF2 rounds for the claim/seal master key (matches the password and
/// room-key derivations; one derivation per claim on each side).
pub const PAIRING_PBKDF2_ITERATIONS: u32 = 600_000;

/// `PairingResult.reason_code` values (see `wire::TeacherPacket`).
pub const PAIRING_OK: u8 = 0;
/// No active code: never generated, already used, expired, cancelled or
/// invalidated after too many wrong attempts. One generic reason so the
/// LAN cannot probe which of those happened.
pub const PAIRING_NO_ACTIVE_CODE: u8 = 1;
/// A code is active but the claim proof did not match (wrong pairing code
/// or wrong room code — deliberately indistinguishable).
pub const PAIRING_WRONG_CODE: u8 = 2;
/// The teacher has not set a password yet, so there is no hash to deliver.
pub const PAIRING_PASSWORD_NOT_SET: u8 = 3;

/// Generate a fresh 6-digit pairing code from the OS CSPRNG.
/// Rejection sampling avoids modulo bias.
pub fn generate_pairing_code() -> String {
    loop {
        let bytes = random_bytes(4);
        let value = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        // Largest multiple of 1_000_000 below 2^32.
        if value < 4_294_000_000 {
            return format!("{:06}", value % 1_000_000);
        }
    }
}

/// Normalize what the teacher typed on the student PC: spaces and hyphens
/// used for grouping (`123 456`, `123-456`) are stripped; the result must
/// be exactly 6 digits.
pub fn normalize_pairing_code(raw: &str) -> Result<String, String> {
    let code: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if code.len() == PAIRING_CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit()) {
        Ok(code)
    } else {
        Err("Mã ghép nối gồm đúng 6 chữ số (ví dụ: 123 456). Thầy tạo mã trên máy giáo viên: Cài đặt > Mật khẩu GV & ghép nối.".to_string())
    }
}

/// Group a code for display: `123456` -> `123 456`.
pub fn format_pairing_code(code: &str) -> String {
    // Chỉ cắt khi chắc chắn toàn bộ là chữ số ASCII; chuỗi tiếng Việt
    // dài đúng 6 byte vẫn có thể bị cắt giữa ký tự nhiều byte.
    if code.len() == PAIRING_CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &code[..3], &code[3..])
    } else {
        code.to_string()
    }
}

fn derive_master_with_iterations(
    room_key: &str,
    pairing_code: &str,
    client_nonce: &str,
    server_nonce: &str,
    iterations: u32,
) -> [u8; 32] {
    // Salt binds the derivation to this room and this handshake, so a
    // captured claim cannot be replayed against another room/session and
    // precomputation across rooms is useless. The room key itself is only
    // hashed into the salt, never sent.
    let salt = format!(
        "qlpm-pairing-v1|{}|{client_nonce}|{server_nonce}",
        hex_encode(&sha256(room_key.as_bytes()))
    );
    pbkdf2_hmac_sha256(pairing_code.as_bytes(), salt.as_bytes(), iterations)
}

fn derive_master(
    room_key: &str,
    pairing_code: &str,
    client_nonce: &str,
    server_nonce: &str,
) -> [u8; 32] {
    derive_master_with_iterations(
        room_key,
        pairing_code,
        client_nonce,
        server_nonce,
        PAIRING_PBKDF2_ITERATIONS,
    )
}

fn claim_proof_from_master(master: &[u8; 32], claim_id: &str) -> String {
    hex_encode(&hmac_sha256(
        master,
        format!("qlpm-pairing-claim|{claim_id}").as_bytes(),
    ))
}

/// Proof the installer sends in `AgentPacket::PairingClaim`. Knowing the
/// room key alone is not enough, and neither is the pairing code alone:
/// the master key needs both (plus both nonces).
pub fn pairing_claim_proof(
    room_key: &str,
    pairing_code: &str,
    client_nonce: &str,
    server_nonce: &str,
    claim_id: &str,
) -> String {
    let master = derive_master(room_key, pairing_code, client_nonce, server_nonce);
    claim_proof_from_master(&master, claim_id)
}

/// Everything the teacher needs after a successful claim verification:
/// verify the proof once (one PBKDF2 run) and seal the hash with keys
/// expanded from the same master, instead of deriving twice.
pub struct PairingClaimVerifier {
    master: [u8; 32],
    client_nonce: String,
    server_nonce: String,
}

impl PairingClaimVerifier {
    pub fn new(room_key: &str, pairing_code: &str, client_nonce: &str, server_nonce: &str) -> Self {
        Self {
            master: derive_master(room_key, pairing_code, client_nonce, server_nonce),
            client_nonce: client_nonce.to_string(),
            server_nonce: server_nonce.to_string(),
        }
    }

    /// Constant-time check of the installer's claim proof.
    pub fn verify(&self, claim_id: &str, proof: &str) -> bool {
        let expected = claim_proof_from_master(&self.master, claim_id);
        ct_eq(proof.as_bytes(), expected.as_bytes())
    }

    /// Seal the teacher password hash for this claim. Only the hash is
    /// sealed; the plaintext password never leaves the teacher machine
    /// (it is not stored anywhere in the first place).
    pub fn seal_password_hash(&self, password_hash: &str) -> Vec<u8> {
        seal_with_master(
            &self.master,
            &self.client_nonce,
            &self.server_nonce,
            password_hash,
        )
    }

    /// Seal the password hash together with the teacher's update-signing
    /// public key, so the elevated installer can pin the key that future
    /// self-updates must be signed with. The sealed plaintext is the hash
    /// on the first line and `update_public_key=<64 hex>` on the second;
    /// the packet shape (`PairingResult.sealed_password_hash`) is
    /// unchanged. An invalid public key is never sealed: the payload
    /// falls back to hash-only and the installer then refuses to treat
    /// the machine as pinned (fail-closed on the update path).
    pub fn seal_password_hash_and_update_key(
        &self,
        password_hash: &str,
        update_public_key_hex: &str,
    ) -> Vec<u8> {
        let payload = if is_valid_update_public_key_hex(update_public_key_hex) {
            format!(
                "{password_hash}\n{UPDATE_PUBLIC_KEY_FIELD}={}",
                update_public_key_hex.trim().to_ascii_lowercase()
            )
        } else {
            password_hash.to_string()
        };
        seal_with_master(
            &self.master,
            &self.client_nonce,
            &self.server_nonce,
            &payload,
        )
    }
}

fn seal_key_and_nonce(
    master: &[u8; 32],
    client_nonce: &str,
    server_nonce: &str,
) -> ([u8; 32], [u8; 12], Vec<u8>) {
    let key = hmac_sha256(master, b"qlpm-pairing-seal-key");
    let nonce_full = hmac_sha256(master, b"qlpm-pairing-seal-nonce");
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_full[..12]);
    let aad = format!("qlpm-pairing-result-v1|{client_nonce}|{server_nonce}").into_bytes();
    (key, nonce, aad)
}

fn seal_with_master(
    master: &[u8; 32],
    client_nonce: &str,
    server_nonce: &str,
    password_hash: &str,
) -> Vec<u8> {
    let (key, nonce, aad) = seal_key_and_nonce(master, client_nonce, server_nonce);
    aead_seal(&key, &nonce, &aad, password_hash.as_bytes())
}

/// What a successful pairing claim delivers to the installer: the
/// teacher password hash and, from current teacher builds, the
/// update-signing public key to pin. `update_public_key` is `None` only
/// when the teacher build predates Ed25519 update signing; the installer
/// must then refuse to consider the machine pinned for self-updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingPayload {
    pub password_hash: String,
    pub update_public_key: Option<String>,
}

fn parse_pairing_payload(plain: &str) -> PairingPayload {
    let mut lines = plain.lines();
    let password_hash = lines.next().unwrap_or_default().trim().to_string();
    let mut update_public_key = None;
    for line in lines {
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == UPDATE_PUBLIC_KEY_FIELD && is_valid_update_public_key_hex(value.trim())
            {
                update_public_key = Some(value.trim().to_ascii_lowercase());
            }
        }
    }
    PairingPayload {
        password_hash,
        update_public_key,
    }
}

/// Installer side: open the sealed pairing payload from `PairingResult`.
/// Fails (generic message, no oracle) when the pairing code or room code
/// was wrong, the nonces do not match this claim, or the payload was
/// tampered with. The returned hash is format-checked by the caller
/// before provisioning.
pub fn open_sealed_pairing_payload(
    room_key: &str,
    pairing_code: &str,
    client_nonce: &str,
    server_nonce: &str,
    sealed: &[u8],
) -> Result<PairingPayload, String> {
    let master = derive_master(room_key, pairing_code, client_nonce, server_nonce);
    let plain = open_with_master(&master, client_nonce, server_nonce, sealed)?;
    Ok(parse_pairing_payload(&plain))
}

/// Hash-only view of `open_sealed_pairing_payload`, kept for callers that
/// do not pin the update key.
pub fn open_sealed_password_hash(
    room_key: &str,
    pairing_code: &str,
    client_nonce: &str,
    server_nonce: &str,
    sealed: &[u8],
) -> Result<String, String> {
    Ok(
        open_sealed_pairing_payload(room_key, pairing_code, client_nonce, server_nonce, sealed)?
            .password_hash,
    )
}

fn open_with_master(
    master: &[u8; 32],
    client_nonce: &str,
    server_nonce: &str,
    sealed: &[u8],
) -> Result<String, String> {
    let (key, nonce, aad) = seal_key_and_nonce(master, client_nonce, server_nonce);
    let plain = aead_open(&key, &nonce, &aad, sealed).ok_or_else(|| {
        "Không mở được dữ liệu ghép nối từ máy giáo viên (mã ghép nối/mã phòng chưa khớp hoặc dữ liệu bị sửa). Thầy tạo mã ghép nối mới rồi thử lại.".to_string()
    })?;
    String::from_utf8(plain).map_err(|_| {
        "Dữ liệu ghép nối từ máy giáo viên không hợp lệ. Thầy tạo mã ghép nối mới rồi thử lại."
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const HASH: &str = "qlpm3$pbkdf2-hmac-sha256$600000$00112233445566778899aabbccddeeff$ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

    #[test]
    fn pairing_code_generation_and_normalization() {
        for _ in 0..50 {
            let code = generate_pairing_code();
            assert_eq!(code.len(), 6);
            assert!(code.bytes().all(|b| b.is_ascii_digit()));
            assert_eq!(normalize_pairing_code(&code).unwrap(), code);
            assert_eq!(
                normalize_pairing_code(&format_pairing_code(&code)).unwrap(),
                code
            );
        }
        assert_eq!(normalize_pairing_code("123-456").unwrap(), "123456");
        assert_eq!(normalize_pairing_code(" 000 001 ").unwrap(), "000001");
        for bad in ["", "12345", "1234567", "12345a", "abcdef", "12 34"] {
            assert!(normalize_pairing_code(bad).is_err(), "{bad:?}");
        }
        assert_eq!(format_pairing_code("123456"), "123 456");
        // Chuỗi tiếng Việt dài đúng 6 byte: không cắt giữa ký tự.
        assert_eq!(format_pairing_code("Đề thi"), "Đề thi");
    }

    #[test]
    fn claim_proof_and_sealed_hash_roundtrip() {
        // Low iteration count via the internal helpers: the production
        // wrappers only fix the count at 600k.
        let master = derive_master_with_iterations(
            ROOM_KEY,
            "123456",
            "client-nonce",
            "server-nonce",
            1_000,
        );
        let proof = claim_proof_from_master(&master, "PAIR-abc123");
        let verifier_master = derive_master_with_iterations(
            ROOM_KEY,
            "123456",
            "client-nonce",
            "server-nonce",
            1_000,
        );
        assert_eq!(
            proof,
            claim_proof_from_master(&verifier_master, "PAIR-abc123")
        );

        let sealed = seal_with_master(&master, "client-nonce", "server-nonce", HASH);
        assert!(!sealed.windows(HASH.len()).any(|w| w == HASH.as_bytes()));
        let opened =
            open_with_master(&verifier_master, "client-nonce", "server-nonce", &sealed).unwrap();
        assert_eq!(opened, HASH);
    }

    #[test]
    fn wrong_code_room_or_nonce_cannot_prove_or_open() {
        let master = derive_master_with_iterations(ROOM_KEY, "123456", "cn", "sn", 1_000);
        let proof = claim_proof_from_master(&master, "PAIR-x");
        let sealed = seal_with_master(&master, "cn", "sn", HASH);

        let other_room = "f".repeat(64);
        for (room, code, cn, sn) in [
            (ROOM_KEY, "654321", "cn", "sn"),            // wrong pairing code
            (other_room.as_str(), "123456", "cn", "sn"), // wrong room key
            (ROOM_KEY, "123456", "other", "sn"),         // replayed client nonce
            (ROOM_KEY, "123456", "cn", "other"),         // replayed server nonce
        ] {
            let other = derive_master_with_iterations(room, code, cn, sn, 1_000);
            assert_ne!(proof, claim_proof_from_master(&other, "PAIR-x"));
            assert!(open_with_master(&other, cn, sn, &sealed).is_err());
        }
        // Tampered ciphertext and wrong claim id also fail.
        let mut bad = sealed.clone();
        bad[0] ^= 1;
        assert!(open_with_master(&master, "cn", "sn", &bad).is_err());
        assert_ne!(proof, claim_proof_from_master(&master, "PAIR-y"));
    }
    #[test]
    fn sealed_payload_carries_update_public_key() {
        let teacher = crate::update::UpdateSigningKey::generate();
        let payload = format!(
            "{HASH}\n{}={}",
            crate::update::UPDATE_PUBLIC_KEY_FIELD,
            teacher.public_key_hex()
        );
        let parsed = parse_pairing_payload(&payload);
        assert_eq!(parsed.password_hash, HASH);
        assert_eq!(
            parsed.update_public_key.as_deref(),
            Some(teacher.public_key_hex().as_str())
        );
        // Hash-only payload from an old teacher: no key to pin.
        let old = parse_pairing_payload(HASH);
        assert_eq!(old.password_hash, HASH);
        assert_eq!(old.update_public_key, None);
        // Garbage key line is ignored, never pinned.
        let bad = parse_pairing_payload(&format!("{HASH}\nupdate_public_key=xyz"));
        assert_eq!(bad.update_public_key, None);
    }
}
