//! Pure-Rust cryptographic primitives (zero external crates) for QLPM-AI.
//!
//! Provides SHA-256 (FIPS 180-4, same algorithm as `password.rs`), HMAC-SHA256
//! (RFC 2104), OS randomness, hex helpers, constant-time comparison and
//! ChaCha20-Poly1305 AEAD (RFC 8439).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Compute the standard SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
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

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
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

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// HMAC-SHA256 (RFC 2104) with `key` over `msg`.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        key_block[..32].copy_from_slice(&sha256(key));
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    inner.extend(key_block.iter().map(|b| b ^ 0x36));
    inner.extend_from_slice(msg);
    let inner_hash = sha256(&inner);

    let mut outer = Vec::with_capacity(64 + 32);
    outer.extend(key_block.iter().map(|b| b ^ 0x5c));
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

/// Lower-case hex encoding.
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// Decode a hex string (upper or lower case). Returns `None` on odd length or
/// non-hex characters.
pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    fn val(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((val(pair[0])? << 4) | val(pair[1])?);
    }
    Some(out)
}

/// Constant-time equality for equal-length inputs (length itself is not secret).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(0);

fn random_bytes_fallback(n: usize) -> Vec<u8> {
    // Last-resort entropy mixing; only used if the OS CSPRNG is unavailable.
    let mut out = Vec::with_capacity(n);
    let pid = std::process::id() as u64;
    while out.len() < n {
        let counter = FALLBACK_COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut seed = Vec::with_capacity(64);
        seed.extend_from_slice(b"qlpm-random-fallback");
        seed.extend_from_slice(&nanos.to_be_bytes());
        seed.extend_from_slice(&pid.to_be_bytes());
        seed.extend_from_slice(&counter.to_be_bytes());
        seed.extend_from_slice(&(out.as_ptr() as usize as u64).to_be_bytes());
        out.extend_from_slice(&sha256(&seed));
    }
    out.truncate(n);
    out
}

/// Return `n` cryptographically random bytes from the OS CSPRNG
/// (`/dev/urandom` on Unix, `BCryptGenRandom` on Windows).
pub fn random_bytes(n: usize) -> Vec<u8> {
    if n == 0 {
        return Vec::new();
    }
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let mut buf = vec![0u8; n];
            if f.read_exact(&mut buf).is_ok() {
                return buf;
            }
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(
                algorithm: *mut core::ffi::c_void,
                buffer: *mut u8,
                length: u32,
                flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        if n <= u32::MAX as usize {
            let mut buf = vec![0u8; n];
            // SAFETY: buffer is valid for `n` bytes; NULL algorithm with
            // BCRYPT_USE_SYSTEM_PREFERRED_RNG is the documented usage.
            let status = unsafe {
                BCryptGenRandom(
                    core::ptr::null_mut(),
                    buf.as_mut_ptr(),
                    n as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            if status == 0 {
                return buf;
            }
        }
    }
    random_bytes_fallback(n)
}

// ---------------------------------------------------------------------------
// ChaCha20-Poly1305 AEAD (RFC 8439)
// ---------------------------------------------------------------------------

fn quarter_round(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(12);
    state[a] = state[a].wrapping_add(state[b]);
    state[d] ^= state[a];
    state[d] = state[d].rotate_left(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] ^= state[c];
    state[b] = state[b].rotate_left(7);
}

fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let constants: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&constants);
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes([
            key[i * 4],
            key[i * 4 + 1],
            key[i * 4 + 2],
            key[i * 4 + 3],
        ]);
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes([
            nonce[i * 4],
            nonce[i * 4 + 1],
            nonce[i * 4 + 2],
            nonce[i * 4 + 3],
        ]);
    }
    let initial = state;
    for _ in 0..10 {
        quarter_round(&mut state, 0, 4, 8, 12);
        quarter_round(&mut state, 1, 5, 9, 13);
        quarter_round(&mut state, 2, 6, 10, 14);
        quarter_round(&mut state, 3, 7, 11, 15);
        quarter_round(&mut state, 0, 5, 10, 15);
        quarter_round(&mut state, 1, 6, 11, 12);
        quarter_round(&mut state, 2, 7, 8, 13);
        quarter_round(&mut state, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = state[i].wrapping_add(initial[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], initial_counter: u32, data: &mut [u8]) {
    let mut counter = initial_counter;
    for chunk in data.chunks_mut(64) {
        let keystream = chacha20_block(key, counter, nonce);
        for (byte, ks) in chunk.iter_mut().zip(keystream.iter()) {
            *byte ^= ks;
        }
        counter = counter.wrapping_add(1);
    }
}

/// Poly1305 one-time authenticator (RFC 8439 section 2.5), radix-2^26 limbs.
fn poly1305_mac(msg: &[u8], key: &[u8; 32]) -> [u8; 16] {
    const MASK: u64 = (1 << 26) - 1;
    let t = |i: usize| -> u64 {
        u32::from_le_bytes([key[i], key[i + 1], key[i + 2], key[i + 3]]) as u64
    };
    let (t0, t1, t2, t3) = (t(0), t(4), t(8), t(12));
    let r = [
        t0 & 0x3ff_ffff,
        ((t0 >> 26) | (t1 << 6)) & 0x3ff_ff03,
        ((t1 >> 20) | (t2 << 12)) & 0x3ff_c0ff,
        ((t2 >> 14) | (t3 << 18)) & 0x3f0_3fff,
        (t3 >> 8) & 0x00f_ffff,
    ];
    let s = [0u64, r[1] * 5, r[2] * 5, r[3] * 5, r[4] * 5];
    let mut h = [0u64; 5];

    for block in msg.chunks(16) {
        let full = block.len() == 16;
        let mut padded = [0u8; 16];
        padded[..block.len()].copy_from_slice(block);
        if !full {
            padded[block.len()] = 1;
        }
        let m = |i: usize| -> u64 {
            u32::from_le_bytes([padded[i], padded[i + 1], padded[i + 2], padded[i + 3]]) as u64
        };
        let (m0, m1, m2, m3) = (m(0), m(4), m(8), m(12));
        h[0] += m0 & MASK;
        h[1] += ((m0 >> 26) | (m1 << 6)) & MASK;
        h[2] += ((m1 >> 20) | (m2 << 12)) & MASK;
        h[3] += ((m2 >> 14) | (m3 << 18)) & MASK;
        h[4] += (m3 >> 8) + if full { 1 << 24 } else { 0 };

        let d = [
            h[0] * r[0] + h[1] * s[4] + h[2] * s[3] + h[3] * s[2] + h[4] * s[1],
            h[0] * r[1] + h[1] * r[0] + h[2] * s[4] + h[3] * s[3] + h[4] * s[2],
            h[0] * r[2] + h[1] * r[1] + h[2] * r[0] + h[3] * s[4] + h[4] * s[3],
            h[0] * r[3] + h[1] * r[2] + h[2] * r[1] + h[3] * r[0] + h[4] * s[4],
            h[0] * r[4] + h[1] * r[3] + h[2] * r[2] + h[3] * r[1] + h[4] * r[0],
        ];
        let mut d = d;
        let mut c = d[0] >> 26;
        h[0] = d[0] & MASK;
        d[1] += c;
        c = d[1] >> 26;
        h[1] = d[1] & MASK;
        d[2] += c;
        c = d[2] >> 26;
        h[2] = d[2] & MASK;
        d[3] += c;
        c = d[3] >> 26;
        h[3] = d[3] & MASK;
        d[4] += c;
        c = d[4] >> 26;
        h[4] = d[4] & MASK;
        h[0] += c * 5;
        c = h[0] >> 26;
        h[0] &= MASK;
        h[1] += c;
    }

    // Full carry propagation.
    let mut c = h[1] >> 26;
    h[1] &= MASK;
    h[2] += c;
    c = h[2] >> 26;
    h[2] &= MASK;
    h[3] += c;
    c = h[3] >> 26;
    h[3] &= MASK;
    h[4] += c;
    c = h[4] >> 26;
    h[4] &= MASK;
    h[0] += c * 5;
    c = h[0] >> 26;
    h[0] &= MASK;
    h[1] += c;

    // Compute h + -p and select h if h < p, else h - p.
    let mut g = [0u64; 5];
    g[0] = h[0] + 5;
    c = g[0] >> 26;
    g[0] &= MASK;
    g[1] = h[1] + c;
    c = g[1] >> 26;
    g[1] &= MASK;
    g[2] = h[2] + c;
    c = g[2] >> 26;
    g[2] &= MASK;
    g[3] = h[3] + c;
    c = g[3] >> 26;
    g[3] &= MASK;
    let g4_signed = (h[4] + c) as i64 - (1i64 << 26);
    let chosen = if g4_signed >= 0 {
        g[4] = g4_signed as u64;
        g
    } else {
        h
    };

    // Serialize modulo 2^128 and add the pad (second half of the key).
    let mut f = [
        (chosen[0] | (chosen[1] << 26)) as u32,
        ((chosen[1] >> 6) | (chosen[2] << 20)) as u32,
        ((chosen[2] >> 12) | (chosen[3] << 14)) as u32,
        ((chosen[3] >> 18) | (chosen[4] << 8)) as u32,
    ];
    let mut carry = 0u64;
    for i in 0..4 {
        let pad = u32::from_le_bytes([
            key[16 + i * 4],
            key[17 + i * 4],
            key[18 + i * 4],
            key[19 + i * 4],
        ]) as u64;
        let sum = f[i] as u64 + pad + carry;
        f[i] = sum as u32;
        carry = sum >> 32;
    }
    let mut out = [0u8; 16];
    for i in 0..4 {
        out[i * 4..i * 4 + 4].copy_from_slice(&f[i].to_le_bytes());
    }
    out
}

fn aead_poly_data(aad: &[u8], ciphertext: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(aad.len() + ciphertext.len() + 48);
    data.extend_from_slice(aad);
    while data.len() % 16 != 0 {
        data.push(0);
    }
    let ct_start = data.len();
    data.extend_from_slice(ciphertext);
    while (data.len() - ct_start) % 16 != 0 {
        data.push(0);
    }
    data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    data
}

fn aead_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let block0 = chacha20_block(key, 0, nonce);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&block0[..32]);
    poly1305_mac(&aead_poly_data(aad, ciphertext), &poly_key)
}

/// ChaCha20-Poly1305 seal: returns `ciphertext || 16-byte tag`.
pub fn aead_seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let mut ct = pt.to_vec();
    chacha20_xor(key, nonce, 1, &mut ct);
    let tag = aead_tag(key, nonce, aad, &ct);
    ct.extend_from_slice(&tag);
    ct
}

/// ChaCha20-Poly1305 open of `ciphertext || tag`. Returns `None` if the tag
/// does not verify (constant-time comparison) or the input is too short.
pub fn aead_open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    if ct.len() < 16 {
        return None;
    }
    let (ciphertext, tag) = ct.split_at(ct.len() - 16);
    let expected = aead_tag(key, nonce, aad, ciphertext);
    if !ct_eq(&expected, tag) {
        return None;
    }
    let mut pt = ciphertext.to_vec();
    chacha20_xor(key, nonce, 1, &mut pt);
    Some(pt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_nist_vector() {
        assert_eq!(
            hex_encode(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex_encode(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // Test Case 1
        assert_eq!(
            hex_encode(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test Case 2
        assert_eq!(
            hex_encode(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test Case 6 (key longer than block size)
        assert_eq!(
            hex_encode(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn hex_and_ct_eq() {
        assert_eq!(hex_encode(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(hex_decode("00ABff"), Some(vec![0x00, 0xab, 0xff]));
        assert_eq!(hex_decode(""), Some(vec![]));
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn random_bytes_length_and_uniqueness() {
        let a = random_bytes(32);
        let b = random_bytes(32);
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(random_bytes(0).is_empty());
    }

    #[test]
    fn poly1305_rfc8439_vector() {
        // RFC 8439 section 2.5.2
        let key_vec =
            hex_decode("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b")
                .unwrap();
        let mut key = [0u8; 32];
        key.copy_from_slice(&key_vec);
        let tag = poly1305_mac(b"Cryptographic Forum Research Group", &key);
        assert_eq!(hex_encode(&tag), "a8061dc1305136c6c22b8baf0c0127a9");
    }

    #[test]
    fn aead_rfc8439_vector() {
        // RFC 8439 section 2.8.2 / A.5
        let key_vec =
            hex_decode("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f")
                .unwrap();
        let mut key = [0u8; 32];
        key.copy_from_slice(&key_vec);
        let nonce_vec = hex_decode("070000004041424344454647").unwrap();
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&nonce_vec);
        let aad = hex_decode("50515253c0c1c2c3c4c5c6c7").unwrap();
        let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let sealed = aead_seal(&key, &nonce, &aad, pt);
        assert_eq!(
            hex_encode(&sealed),
            concat!(
                "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6",
                "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36",
                "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc",
                "3ff4def08e4b7a9de576d26586cec64b61161ae10b594f09e26a7e902ecbd0600691"
            )
        );
        assert_eq!(aead_open(&key, &nonce, &aad, &sealed).unwrap(), pt);
        // Tampering with ciphertext, tag or AAD must fail.
        let mut bad = sealed.clone();
        bad[0] ^= 1;
        assert!(aead_open(&key, &nonce, &aad, &bad).is_none());
        let mut bad_tag = sealed.clone();
        let last = bad_tag.len() - 1;
        bad_tag[last] ^= 1;
        assert!(aead_open(&key, &nonce, &aad, &bad_tag).is_none());
        assert!(aead_open(&key, &nonce, b"other aad", &sealed).is_none());
        assert!(aead_open(&key, &nonce, &aad, &sealed[..8]).is_none());
    }

    #[test]
    fn aead_roundtrip_empty_and_large() {
        let key = [7u8; 32];
        let nonce = [9u8; 12];
        for pt in [&b""[..], b"x", &[0x5au8; 4096][..]] {
            let sealed = aead_seal(&key, &nonce, b"aad", pt);
            assert_eq!(sealed.len(), pt.len() + 16);
            assert_eq!(aead_open(&key, &nonce, b"aad", &sealed).unwrap(), pt);
        }
    }
}
