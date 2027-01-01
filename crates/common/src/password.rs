//! Teacher password hashing: PBKDF2-HMAC-SHA256 (RFC 8018) with a
//! cryptographically random salt, zero external dependencies.
//!
//! New hashes use the versioned format
//! `qlpm3$pbkdf2-hmac-sha256$<iterations>$<salt_hex>$<derived_key_hex>`.
//! Legacy `qlpm2$<iterations>$<salt>$<hex>` hashes (iterated SHA-256,
//! 12_000 rounds in v1.1) are still *verified* so existing installs can
//! upgrade gradually, but are never produced any more; see
//! [`password_hash_needs_upgrade`].
//!
//! This module is intentionally self-contained (its own SHA-256/HMAC) so it
//! does not depend on any other module's API.

/// PBKDF2-HMAC-SHA256 iteration count for newly created hashes.
///
/// 600_000 is the OWASP (2023+) recommendation for PBKDF2-HMAC-SHA256.
/// Hashing/verifying only happens at install, uninstall and emergency
/// unlock — never on a hot path — so even a slow student PC spending
/// roughly a second here is acceptable, while offline guessing against a
/// leaked hash is made ~50x more expensive than the old 12_000-round scheme.
pub const PBKDF2_ITERATIONS: u32 = 600_000;

/// Minimum length (in Unicode scalar values) for a newly set password.
pub const MIN_PASSWORD_CHARS: usize = 10;

/// Salt length for new hashes, in bytes (128 bits).
pub const SALT_BYTES: usize = 16;

/// Upper bound accepted when *verifying* a stored hash. A tampered config
/// must not be able to make verification hang for minutes.
const MAX_VERIFY_ITERATIONS: u32 = 2_000_000;
/// Upper bound for the legacy iterated-SHA-256 scheme (v1.1 used 12_000).
const MAX_LEGACY_ITERATIONS: u32 = 500_000;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn compress(h: &mut [u32; 8], block: &[u8]) {
    debug_assert_eq!(block.len(), 64);
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *slot = slot.wrapping_add(v);
    }
}

/// Incremental SHA-256 (FIPS 180-4). Cloneable so HMAC can pre-absorb the
/// ipad/opad block once and reuse the state for every PBKDF2 round.
#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            h: H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                compress(&mut self.h, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            compress(&mut self.h, &data[..64]);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0]);
        }
        // Append length without it counting into total_len again: write the
        // final block directly (buf_len is 56, 8 bytes remain).
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        compress(&mut self.h, &block);
        let mut out = [0u8; 32];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// Compute standard SHA-256 digest.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    for pair in bytes.chunks_exact(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

/// HMAC-SHA256 (RFC 2104) with pre-absorbed pad states.
struct HmacSha256 {
    inner: Sha256,
    outer: Sha256,
}

impl HmacSha256 {
    fn new(key: &[u8]) -> Self {
        let mut key_block = [0u8; 64];
        if key.len() > 64 {
            key_block[..32].copy_from_slice(&sha256(key));
        } else {
            key_block[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0u8; 64];
        let mut opad = [0u8; 64];
        for i in 0..64 {
            ipad[i] = key_block[i] ^ 0x36;
            opad[i] = key_block[i] ^ 0x5c;
        }
        let mut inner = Sha256::new();
        inner.update(&ipad);
        let mut outer = Sha256::new();
        outer.update(&opad);
        Self { inner, outer }
    }

    fn mac(&self, parts: &[&[u8]]) -> [u8; 32] {
        let mut inner = self.inner.clone();
        for part in parts {
            inner.update(part);
        }
        let inner_digest = inner.finalize();
        let mut outer = self.outer.clone();
        outer.update(&inner_digest);
        outer.finalize()
    }
}

/// HMAC-SHA256 of `data` under `key`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    HmacSha256::new(key).mac(&[data])
}

/// PBKDF2-HMAC-SHA256 (RFC 8018), deriving a 32-byte key.
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let hmac = HmacSha256::new(password);
    // Single block (dkLen == hLen): U1 = PRF(password, salt || INT32_BE(1)).
    let mut u = hmac.mac(&[salt, &1u32.to_be_bytes()]);
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = hmac.mac(&[&u]);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

/// Fill `buf` with cryptographically secure random bytes from the OS.
///
/// Windows: `BCryptGenRandom` with the system-preferred RNG.
/// Other platforms: `/dev/urandom`. There is deliberately **no**
/// time/PID-based fallback: if the OS RNG is unavailable, hashing fails
/// closed instead of producing a predictable salt.
pub fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                h_algorithm: *mut core::ffi::c_void,
                pb_buffer: *mut u8,
                cb_buffer: u32,
                dw_flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        // SAFETY: buf is a valid writable slice; flags request the system
        // preferred RNG, for which the algorithm handle must be NULL.
        let status = unsafe {
            BCryptGenRandom(
                core::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err(format!(
                "Không sinh được muối ngẫu nhiên (BCryptGenRandom lỗi {status:#010x})."
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        let mut file = std::fs::File::open("/dev/urandom")
            .map_err(|e| format!("Không mở được /dev/urandom để sinh muối: {e}"))?;
        file.read_exact(buf)
            .map_err(|e| format!("Không đọc đủ byte ngẫu nhiên từ /dev/urandom: {e}"))
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validate a password that is about to be *set* (install / change).
/// Verification of an existing password does not apply this policy, so a
/// legacy short password can still be used to uninstall/upgrade.
pub fn validate_new_password(password: &str) -> Result<(), String> {
    if password.chars().any(|c| c.is_control()) {
        return Err("Mật khẩu không được chứa ký tự điều khiển (xuống dòng, tab...).".to_string());
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "Mật khẩu bảo vệ phải có ít nhất {MIN_PASSWORD_CHARS} ký tự."
        ));
    }
    Ok(())
}

/// Hash a teacher protection password with a fresh CSPRNG salt ->
/// `qlpm3$pbkdf2-hmac-sha256$600000$<salt_hex>$<derived_key_hex>`.
pub fn hash_password(password: &str) -> Result<String, String> {
    validate_new_password(password)?;
    let mut salt = [0u8; SALT_BYTES];
    random_bytes(&mut salt)?;
    let derived = pbkdf2_hmac_sha256(password.as_bytes(), &salt, PBKDF2_ITERATIONS);
    Ok(format!(
        "qlpm3$pbkdf2-hmac-sha256${PBKDF2_ITERATIONS}${}${}",
        to_hex(&salt),
        to_hex(&derived)
    ))
}

/// Legacy v1.1 iterated SHA-256, kept only to verify old hashes.
fn legacy_stretched_hash(password: &str, salt: &str, iterations: u32) -> [u8; 32] {
    let mut input = Vec::with_capacity(password.len() + salt.len() + 12);
    input.extend_from_slice(b"QLPM-AI-v1:");
    input.extend_from_slice(salt.as_bytes());
    input.push(b':');
    input.extend_from_slice(password.as_bytes());
    let mut digest = sha256(&input);
    for round in 1..iterations {
        let mut next = Vec::with_capacity(32 + salt.len() + 4);
        next.extend_from_slice(&digest);
        next.extend_from_slice(salt.as_bytes());
        next.extend_from_slice(&round.to_be_bytes());
        digest = sha256(&next);
    }
    digest
}

/// Verify a candidate password against a stored hash in constant time.
/// Accepts both the current `qlpm3` PBKDF2 format and legacy `qlpm2`.
/// An empty or malformed stored hash never verifies.
pub fn verify_password(candidate: &str, stored_hash: &str) -> bool {
    let stored = stored_hash.trim();
    if stored.is_empty() || candidate.is_empty() {
        return false;
    }
    let parts: Vec<&str> = stored.split('$').collect();
    match parts.first().copied() {
        Some("qlpm3") => {
            if parts.len() != 5 || parts[1] != "pbkdf2-hmac-sha256" {
                return false;
            }
            let Ok(iterations) = parts[2].parse::<u32>() else {
                return false;
            };
            if iterations == 0 || iterations > MAX_VERIFY_ITERATIONS {
                return false;
            }
            let (Some(salt), Some(expected)) = (from_hex(parts[3]), from_hex(parts[4])) else {
                return false;
            };
            if salt.len() < 8 || expected.len() != 32 {
                return false;
            }
            let actual = pbkdf2_hmac_sha256(candidate.as_bytes(), &salt, iterations);
            constant_time_eq(&actual, &expected)
        }
        Some("qlpm2") => {
            if parts.len() != 4 {
                return false;
            }
            let Ok(iterations) = parts[1].parse::<u32>() else {
                return false;
            };
            if iterations == 0 || iterations > MAX_LEGACY_ITERATIONS {
                return false;
            }
            let Some(expected) = from_hex(parts[3]) else {
                return false;
            };
            if expected.len() != 32 {
                return false;
            }
            let actual = legacy_stretched_hash(candidate, parts[2], iterations);
            constant_time_eq(&actual, &expected)
        }
        _ => false,
    }
}

/// True if `stored_hash` is a legacy/weak hash that should be replaced with
/// a fresh [`hash_password`] at the next successful password entry or
/// re-install. Empty/malformed hashes also count as needing replacement.
pub fn password_hash_needs_upgrade(stored_hash: &str) -> bool {
    let parts: Vec<&str> = stored_hash.trim().split('$').collect();
    if parts.len() != 5 || parts[0] != "qlpm3" || parts[1] != "pbkdf2-hmac-sha256" {
        return true;
    }
    match parts[2].parse::<u32>() {
        Ok(iterations) => {
            iterations < PBKDF2_ITERATIONS
                || iterations > MAX_VERIFY_ITERATIONS
                || from_hex(parts[3])
                    .map(|salt| salt.len() < SALT_BYTES)
                    .unwrap_or(true)
                || from_hex(parts[4]).map(|dk| dk.len() != 32).unwrap_or(true)
        }
        Err(_) => true,
    }
}

/// True only for a well-formed current-format hash at full strength
/// (`qlpm3` PBKDF2-HMAC-SHA256, >= [`PBKDF2_ITERATIONS`] rounds, 128-bit
/// salt, 256-bit derived key, no stray whitespace/control characters).
/// Pairing claims and teacher-pushed hash updates accept nothing weaker:
/// a legacy `qlpm2` hash or a tampered value must never replace the
/// emergency-unlock hash on a student machine.
pub fn is_current_password_hash(stored_hash: &str) -> bool {
    stored_hash == stored_hash.trim()
        && !stored_hash
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
        && !password_hash_needs_upgrade(stored_hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            to_hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // 56-byte message exercises the two-block padding path.
        assert_eq!(
            to_hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn hmac_sha256_matches_rfc4231() {
        // RFC 4231 test case 1.
        assert_eq!(
            to_hex(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // RFC 4231 test case 2.
        assert_eq!(
            to_hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // RFC 4231 test case 6 (key longer than block size).
        assert_eq!(
            to_hex(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn pbkdf2_hmac_sha256_matches_known_vectors() {
        // Widely published PBKDF2-HMAC-SHA256 vectors, password="password",
        // salt="salt", dkLen=32.
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha256(b"password", b"salt", 1)),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha256(b"password", b"salt", 2)),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        assert_eq!(
            to_hex(&pbkdf2_hmac_sha256(b"password", b"salt", 4096)),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn password_hash_and_verify_roundtrip() {
        let hashed = hash_password("GV@PhongMay2026").expect("valid password");
        assert!(
            hashed.starts_with(&format!("qlpm3$pbkdf2-hmac-sha256${PBKDF2_ITERATIONS}$")),
            "unexpected format: {hashed}"
        );
        let parts: Vec<&str> = hashed.split('$').collect();
        assert_eq!(parts[3].len(), SALT_BYTES * 2, "salt must be >= 16 bytes");
        assert!(verify_password("GV@PhongMay2026", &hashed));
        assert!(!verify_password("GV@PhongMay2027", &hashed));
        assert!(!verify_password("", &hashed));
        assert!(!password_hash_needs_upgrade(&hashed));
    }

    #[test]
    fn salts_are_random_per_hash() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 32]);
    }

    #[test]
    fn legacy_qlpm2_hash_still_verifies_and_needs_upgrade() {
        // Produced by the v1.1 algorithm (12_000 iterated SHA-256 rounds).
        let legacy = "qlpm2$12000$0123456789abcdef01234567$\
                      5d73807b3a245cc9b34add3443797d9ea5f1076593f0a1670ab4496814f72e0b";
        assert!(verify_password("MatKhauCu#2026", legacy));
        assert!(!verify_password("MatKhauCu#2027", legacy));
        assert!(password_hash_needs_upgrade(legacy));
    }

    #[test]
    fn rejects_short_or_control_passwords_when_setting() {
        assert!(
            hash_password("123456789").is_err(),
            "9 chars must be rejected"
        );
        assert!(validate_new_password("123456789").is_err());
        assert!(
            validate_new_password("1234567890").is_ok(),
            "10 chars is the minimum"
        );
        assert!(validate_new_password("mat khau co khoang trang").is_ok());
        assert!(validate_new_password("matkhau\nroom_key=x").is_err());
        assert!(validate_new_password("").is_err());
    }

    #[test]
    fn malformed_or_empty_hash_never_verifies() {
        for stored in [
            "",
            "   ",
            "qlpm3$pbkdf2-hmac-sha256$0$00$00",
            "qlpm3$pbkdf2-hmac-sha256$999999999$0011223344556677$00",
            "qlpm3$argon2$600000$00112233445566778899aabbccddeeff$00",
            "qlpm2$0$salt$00",
            "khong-phai-hash",
        ] {
            assert!(!verify_password("bat-ky-mat-khau-nao", stored), "{stored}");
            assert!(password_hash_needs_upgrade(stored), "{stored}");
        }
    }
}
