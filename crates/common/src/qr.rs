//! Pure-Rust offline ISO/IEC 18004 QR Code encoder & SVG renderer for QLPM-AI.
//!
//! Supports Byte mode, Error Correction Level M, Versions 1..=6 (up to 106 bytes),
//! covering every LAN pairing URL (e.g. `http://192.168.100.254:8788/`) with zero
//! external dependencies and zero network access.

const MAX_BYTES: usize = 106;
const FORMAT_MASK: u16 = 0x5412;
const FORMAT_POLY: u16 = 0x537;
const EC_LEVEL_M_BITS: u16 = 0b00;

#[derive(Debug, Clone, Copy)]
struct VersionSpec {
    version: u8,
    size: usize,
    num_blocks: usize,
    data_cw_per_block: usize,
    ec_cw_per_block: usize,
    max_bytes: usize,
    align_center: Option<usize>,
    remainder_bits: usize,
}

const VERSION_SPECS: [VersionSpec; 6] = [
    VersionSpec {
        version: 1,
        size: 21,
        num_blocks: 1,
        data_cw_per_block: 16,
        ec_cw_per_block: 10,
        max_bytes: 14,
        align_center: None,
        remainder_bits: 0,
    },
    VersionSpec {
        version: 2,
        size: 25,
        num_blocks: 1,
        data_cw_per_block: 28,
        ec_cw_per_block: 16,
        max_bytes: 26,
        align_center: Some(18),
        remainder_bits: 7,
    },
    VersionSpec {
        version: 3,
        size: 29,
        num_blocks: 1,
        data_cw_per_block: 44,
        ec_cw_per_block: 26,
        max_bytes: 42,
        align_center: Some(22),
        remainder_bits: 7,
    },
    VersionSpec {
        version: 4,
        size: 33,
        num_blocks: 2,
        data_cw_per_block: 32,
        ec_cw_per_block: 18,
        max_bytes: 62,
        align_center: Some(26),
        remainder_bits: 7,
    },
    VersionSpec {
        version: 5,
        size: 37,
        num_blocks: 2,
        data_cw_per_block: 43,
        ec_cw_per_block: 24,
        max_bytes: 84,
        align_center: Some(30),
        remainder_bits: 7,
    },
    VersionSpec {
        version: 6,
        size: 41,
        num_blocks: 4,
        data_cw_per_block: 27,
        ec_cw_per_block: 16,
        max_bytes: 106,
        align_center: Some(34),
        remainder_bits: 7,
    },
];

/// Encoded QR Code matrix (dark module = `true`, light module = `false`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrCode {
    pub version: u8,
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrCode {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

/// Encode arbitrary bytes (1..=106 bytes) into an ISO/IEC 18004 QR Code (EC Level M).
pub fn encode_bytes(data: &[u8]) -> Result<QrCode, String> {
    if data.len() > MAX_BYTES {
        return Err(format!(
            "Dữ liệu QR quá dài ({} bytes, tối đa {MAX_BYTES} bytes).",
            data.len()
        ));
    }
    let spec = VERSION_SPECS
        .iter()
        .find(|s| data.len() <= s.max_bytes)
        .ok_or_else(|| "Không chọn được phiên bản QR phù hợp.".to_string())?;

    let total_data_cw = spec.num_blocks * spec.data_cw_per_block;
    let data_codewords = build_byte_mode_codewords(data, total_data_cw);
    let interleaved = build_interleaved_codewords(&data_codewords, spec);

    let (base_modules, is_func) = build_base_matrix(spec, &interleaved);

    let mut best_mask = 0u8;
    let mut best_penalty = usize::MAX;
    let mut best_modules = Vec::new();
    for mask in 0u8..8 {
        let mut candidate = base_modules.clone();
        apply_mask(&mut candidate, &is_func, spec.size, mask);
        write_format_info(&mut candidate, spec.size, mask);
        let penalty = compute_penalty(&candidate, spec.size);
        if penalty < best_penalty {
            best_penalty = penalty;
            best_mask = mask;
            best_modules = candidate;
        }
    }
    let _ = best_mask;

    Ok(QrCode {
        version: spec.version,
        size: spec.size,
        modules: best_modules,
    })
}

/// Render a UTF-8 string (e.g. pairing URL) as a compact, crisp, 100% offline SVG.
pub fn render_svg(data: &str, quiet_zone: usize) -> Result<String, String> {
    let qr = encode_bytes(data.as_bytes())?;
    let total = qr.size + quiet_zone.saturating_mul(2);
    let mut path = String::new();
    for y in 0..qr.size {
        let mut x = 0;
        while x < qr.size {
            if !qr.get(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < qr.size && qr.get(x, y) {
                x += 1;
            }
            let run = x - start;
            use std::fmt::Write;
            let _ = write!(
                path,
                "M{},{}h{}v1h-{}z",
                start + quiet_zone,
                y + quiet_zone,
                run,
                run
            );
        }
    }
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" shape-rendering="crispEdges"><rect width="{total}" height="{total}" fill="#ffffff"/><path fill="#0f172a" d="{path}"/></svg>"##
    ))
}

fn push_bits(bits: &mut Vec<bool>, value: u32, width: u8) {
    for shift in (0..width).rev() {
        bits.push(((value >> shift) & 1) != 0);
    }
}

fn build_byte_mode_codewords(data: &[u8], total_data_cw: usize) -> Vec<u8> {
    let total_bits = total_data_cw * 8;
    let mut bits = Vec::with_capacity(total_bits);
    // Byte mode indicator: 0100
    push_bits(&mut bits, 0b0100, 4);
    // Character count indicator (8 bits for versions 1..=9)
    push_bits(&mut bits, data.len() as u32, 8);
    for &b in data {
        push_bits(&mut bits, b as u32, 8);
    }
    // Terminator: up to 4 zero bits
    let term_len = (total_bits - bits.len()).min(4);
    bits.resize(bits.len() + term_len, false);
    // Pad to byte boundary
    while bits.len() % 8 != 0 {
        bits.push(false);
    }

    let mut codewords = Vec::with_capacity(total_data_cw);
    for chunk in bits.chunks(8) {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | u8::from(bit);
        }
        codewords.push(byte);
    }
    let mut pad_idx = 0usize;
    while codewords.len() < total_data_cw {
        codewords.push(if pad_idx % 2 == 0 { 0xEC } else { 0x11 });
        pad_idx += 1;
    }
    codewords
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let carry = (a & 0x80) != 0;
        a <<= 1;
        if carry {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn gf_pow2(exp: usize) -> u8 {
    let mut v = 1u8;
    for _ in 0..exp {
        v = gf_mul(v, 2);
    }
    v
}

/// Generator polynomial coefficients (highest degree first, length `ec_len + 1`).
fn rs_generator(ec_len: usize) -> Vec<u8> {
    let mut gen = vec![1u8];
    for i in 0..ec_len {
        let root = gf_pow2(i);
        let mut next = vec![0u8; gen.len() + 1];
        for (j, &c) in gen.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf_mul(c, root);
        }
        gen = next;
    }
    gen
}

fn rs_compute_ec(data: &[u8], ec_len: usize) -> Vec<u8> {
    let gen = rs_generator(ec_len);
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ec_len - 1] = 0;
        if factor != 0 {
            for j in 0..ec_len {
                rem[j] ^= gf_mul(gen[j + 1], factor);
            }
        }
    }
    rem
}

fn build_interleaved_codewords(data: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut data_blocks = Vec::with_capacity(spec.num_blocks);
    let mut ec_blocks = Vec::with_capacity(spec.num_blocks);
    for b in 0..spec.num_blocks {
        let start = b * spec.data_cw_per_block;
        let block = &data[start..start + spec.data_cw_per_block];
        ec_blocks.push(rs_compute_ec(block, spec.ec_cw_per_block));
        data_blocks.push(block);
    }
    let mut out =
        Vec::with_capacity(spec.num_blocks * (spec.data_cw_per_block + spec.ec_cw_per_block));
    for i in 0..spec.data_cw_per_block {
        for block in &data_blocks {
            out.push(block[i]);
        }
    }
    for i in 0..spec.ec_cw_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

fn set_func(
    modules: &mut [bool],
    is_func: &mut [bool],
    size: usize,
    x: usize,
    y: usize,
    dark: bool,
) {
    let idx = y * size + x;
    modules[idx] = dark;
    is_func[idx] = true;
}

fn draw_finder(
    modules: &mut [bool],
    is_func: &mut [bool],
    size: usize,
    origin_x: usize,
    origin_y: usize,
) {
    for dy in -1isize..=7 {
        for dx in -1isize..=7 {
            let x = origin_x as isize + dx;
            let y = origin_y as isize + dy;
            if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
                continue;
            }
            let dark = if (0..=6).contains(&dx) && (0..=6).contains(&dy) {
                dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy))
            } else {
                false
            };
            set_func(modules, is_func, size, x as usize, y as usize, dark);
        }
    }
}

fn draw_alignment(modules: &mut [bool], is_func: &mut [bool], size: usize, cx: usize, cy: usize) {
    for dy in -2isize..=2 {
        for dx in -2isize..=2 {
            let x = (cx as isize + dx) as usize;
            let y = (cy as isize + dy) as usize;
            let dist = dx.abs().max(dy.abs());
            set_func(modules, is_func, size, x, y, dist != 1);
        }
    }
}

fn reserve_format_info(is_func: &mut [bool], size: usize) {
    for i in 0..=5 {
        is_func[8 * size + i] = true;
        is_func[i * size + 8] = true;
    }
    is_func[8 * size + 7] = true;
    is_func[8 * size + 8] = true;
    is_func[7 * size + 8] = true;
    for i in 0..7 {
        is_func[(size - 1 - i) * size + 8] = true;
    }
    for i in 0..8 {
        is_func[8 * size + (size - 8 + i)] = true;
    }
}

fn build_base_matrix(spec: &VersionSpec, codewords: &[u8]) -> (Vec<bool>, Vec<bool>) {
    let size = spec.size;
    let mut modules = vec![false; size * size];
    let mut is_func = vec![false; size * size];

    // 3 finder patterns + 1-module white separators
    draw_finder(&mut modules, &mut is_func, size, 0, 0);
    draw_finder(&mut modules, &mut is_func, size, size - 7, 0);
    draw_finder(&mut modules, &mut is_func, size, 0, size - 7);

    // Alignment pattern for versions 2..=6
    if let Some(c) = spec.align_center {
        draw_alignment(&mut modules, &mut is_func, size, c, c);
    }

    // Timing patterns (row 6 and column 6)
    for i in 8..(size - 8) {
        let dark = (i % 2) == 0;
        set_func(&mut modules, &mut is_func, size, i, 6, dark);
        set_func(&mut modules, &mut is_func, size, 6, i, dark);
    }

    // Fixed dark module
    set_func(&mut modules, &mut is_func, size, 8, size - 8, true);

    // Reserve both 15-bit format information strips
    reserve_format_info(&mut is_func, size);

    // Place data + EC bits + remainder bits in standard zigzag order
    let total_bits = codewords.len() * 8 + spec.remainder_bits;
    let mut bit_idx = 0usize;
    let mut upward = true;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for dx in 0..2isize {
                let x = (right - dx) as usize;
                let idx = y * size + x;
                if is_func[idx] {
                    continue;
                }
                let bit = if bit_idx < codewords.len() * 8 {
                    let byte = codewords[bit_idx / 8];
                    ((byte >> (7 - (bit_idx % 8))) & 1) != 0
                } else {
                    false
                };
                if bit_idx < total_bits {
                    modules[idx] = bit;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }

    (modules, is_func)
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (y + x) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (y + x) % 3 == 0,
        4 => ((y / 2) + (x / 3)) % 2 == 0,
        5 => ((y * x) % 2) + ((y * x) % 3) == 0,
        6 => (((y * x) % 2) + ((y * x) % 3)) % 2 == 0,
        7 => (((y + x) % 2) + ((y * x) % 3)) % 2 == 0,
        _ => false,
    }
}

fn apply_mask(modules: &mut [bool], is_func: &[bool], size: usize, mask: u8) {
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if !is_func[idx] && mask_bit(mask, x, y) {
                modules[idx] = !modules[idx];
            }
        }
    }
}

fn format_info_bits(mask: u8) -> u16 {
    let data = (EC_LEVEL_M_BITS << 3) | (mask as u16 & 0b111);
    let mut rem = data << 10;
    for bit in (10..=14).rev() {
        if ((rem >> bit) & 1) != 0 {
            rem ^= FORMAT_POLY << (bit - 10);
        }
    }
    ((data << 10) | rem) ^ FORMAT_MASK
}

fn write_format_info(modules: &mut [bool], size: usize, mask: u8) {
    let fmt = format_info_bits(mask);
    let bit = |i: usize| -> bool { ((fmt >> i) & 1) != 0 };

    // Copy 1: around top-left finder
    for x in 0..=5 {
        modules[8 * size + x] = bit(14 - x);
    }
    modules[8 * size + 7] = bit(8);
    modules[8 * size + 8] = bit(7);
    modules[7 * size + 8] = bit(6);
    for y in 0..=5 {
        modules[y * size + 8] = bit(y);
    }

    // Copy 2: bottom-left vertical + top-right horizontal
    for i in 0..7 {
        modules[(size - 1 - i) * size + 8] = bit(14 - i);
    }
    for i in 0..8 {
        modules[8 * size + (size - 8 + i)] = bit(7 - i);
    }
}

fn compute_penalty(modules: &[bool], size: usize) -> usize {
    let mut penalty = 0usize;

    // Rule 1: 5+ consecutive same-colored modules in rows and columns
    for y in 0..size {
        let mut run_color = modules[y * size];
        let mut run_len = 1usize;
        for x in 1..size {
            let c = modules[y * size + x];
            if c == run_color {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    penalty += 3 + (run_len - 5);
                }
                run_color = c;
                run_len = 1;
            }
        }
        if run_len >= 5 {
            penalty += 3 + (run_len - 5);
        }
    }
    for x in 0..size {
        let mut run_color = modules[x];
        let mut run_len = 1usize;
        for y in 1..size {
            let c = modules[y * size + x];
            if c == run_color {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    penalty += 3 + (run_len - 5);
                }
                run_color = c;
                run_len = 1;
            }
        }
        if run_len >= 5 {
            penalty += 3 + (run_len - 5);
        }
    }

    // Rule 2: 2x2 blocks of identical color
    for y in 0..(size - 1) {
        for x in 0..(size - 1) {
            let c = modules[y * size + x];
            if c == modules[y * size + x + 1]
                && c == modules[(y + 1) * size + x]
                && c == modules[(y + 1) * size + x + 1]
            {
                penalty += 3;
            }
        }
    }

    // Rule 3: Finder-like 1:1:3:1:1 patterns preceded/followed by 4 light modules
    const PAT_A: [bool; 11] = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    const PAT_B: [bool; 11] = [
        false, false, false, false, true, false, true, true, true, false, true,
    ];
    for y in 0..size {
        for x in 0..=(size - 11) {
            let mut a = true;
            let mut b = true;
            for k in 0..11 {
                let c = modules[y * size + x + k];
                if c != PAT_A[k] {
                    a = false;
                }
                if c != PAT_B[k] {
                    b = false;
                }
            }
            if a {
                penalty += 40;
            }
            if b {
                penalty += 40;
            }
        }
    }
    for x in 0..size {
        for y in 0..=(size - 11) {
            let mut a = true;
            let mut b = true;
            for k in 0..11 {
                let c = modules[(y + k) * size + x];
                if c != PAT_A[k] {
                    a = false;
                }
                if c != PAT_B[k] {
                    b = false;
                }
            }
            if a {
                penalty += 40;
            }
            if b {
                penalty += 40;
            }
        }
    }

    // Rule 4: balance of dark vs light modules
    let dark = modules.iter().filter(|&&m| m).count();
    let total = modules.len();
    let pct_diff = ((dark as isize * 100 / total as isize) - 50).unsigned_abs();
    penalty += (pct_diff / 5) * 10;

    penalty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bch_remainder(val: u16) -> u16 {
        let mut rem = val;
        for bit in (10..=14).rev() {
            if ((rem >> bit) & 1) != 0 {
                rem ^= FORMAT_POLY << (bit - 10);
            }
        }
        rem
    }

    fn eval_poly_gf(cw: &[u8], x: u8) -> u8 {
        let mut acc = 0u8;
        for &c in cw {
            acc = gf_mul(acc, x) ^ c;
        }
        acc
    }

    fn decode_and_verify_iso(qr: &QrCode) -> Vec<u8> {
        let spec = VERSION_SPECS
            .iter()
            .find(|s| s.version == qr.version)
            .expect("valid version");
        let size = spec.size;
        assert_eq!(qr.size, size);
        assert_eq!(qr.modules.len(), size * size);

        // Verify 3 finder patterns + separators
        let mut is_func = vec![false; size * size];
        for (ox, oy) in [(0, 0), (size - 7, 0), (0, size - 7)] {
            for dy in -1isize..=7 {
                for dx in -1isize..=7 {
                    let x = ox as isize + dx;
                    let y = oy as isize + dy;
                    if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
                        continue;
                    }
                    let expected = if (0..=6).contains(&dx) && (0..=6).contains(&dy) {
                        dx == 0
                            || dx == 6
                            || dy == 0
                            || dy == 6
                            || ((2..=4).contains(&dx) && (2..=4).contains(&dy))
                    } else {
                        false
                    };
                    assert_eq!(
                        qr.get(x as usize, y as usize),
                        expected,
                        "finder mismatch at ({x},{y}) v{}",
                        qr.version
                    );
                    is_func[y as usize * size + x as usize] = true;
                }
            }
        }

        // Alignment pattern (v2..=v6)
        if let Some(c) = spec.align_center {
            for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    let x = (c as isize + dx) as usize;
                    let y = (c as isize + dy) as usize;
                    let expected = dx.abs().max(dy.abs()) != 1;
                    assert_eq!(qr.get(x, y), expected, "align mismatch at ({x},{y})");
                    is_func[y * size + x] = true;
                }
            }
        }

        // Timing patterns
        for i in 8..(size - 8) {
            let expected = (i % 2) == 0;
            assert_eq!(qr.get(i, 6), expected);
            assert_eq!(qr.get(6, i), expected);
            is_func[6 * size + i] = true;
            is_func[i * size + 6] = true;
        }

        // Dark module
        assert!(qr.get(8, size - 8));
        is_func[(size - 8) * size + 8] = true;

        // Read BOTH format info copies and verify match + BCH
        let mut fmt1 = 0u16;
        for x in 0..=5 {
            fmt1 |= u16::from(qr.get(x, 8)) << (14 - x);
        }
        fmt1 |= u16::from(qr.get(7, 8)) << 8;
        fmt1 |= u16::from(qr.get(8, 8)) << 7;
        fmt1 |= u16::from(qr.get(8, 7)) << 6;
        for y in 0..=5 {
            fmt1 |= u16::from(qr.get(8, y)) << y;
        }
        let mut fmt2 = 0u16;
        for i in 0..7 {
            fmt2 |= u16::from(qr.get(8, size - 1 - i)) << (14 - i);
        }
        for i in 0..8 {
            fmt2 |= u16::from(qr.get(size - 8 + i, 8)) << (7 - i);
        }
        assert_eq!(fmt1, fmt2, "format info copies disagree");
        let unmasked_fmt = fmt1 ^ FORMAT_MASK;
        assert_eq!(bch_remainder(unmasked_fmt), 0, "format BCH failed");
        let data_bits = unmasked_fmt >> 10;
        assert_eq!(data_bits >> 3, EC_LEVEL_M_BITS, "EC level must be M");
        let mask = (data_bits & 0b111) as u8;
        reserve_format_info(&mut is_func, size);

        // Extract and unmask bitstream
        let total_cw = spec.num_blocks * (spec.data_cw_per_block + spec.ec_cw_per_block);
        let mut bits = Vec::with_capacity(total_cw * 8);
        let mut upward = true;
        let mut right = size as isize - 1;
        while right >= 1 {
            if right == 6 {
                right -= 1;
            }
            for step in 0..size {
                let y = if upward { size - 1 - step } else { step };
                for dx in 0..2isize {
                    let x = (right - dx) as usize;
                    let idx = y * size + x;
                    if is_func[idx] {
                        continue;
                    }
                    let mut bit = qr.modules[idx];
                    if mask_bit(mask, x, y) {
                        bit = !bit;
                    }
                    if bits.len() < total_cw * 8 {
                        bits.push(bit);
                    }
                }
            }
            upward = !upward;
            right -= 2;
        }
        assert_eq!(bits.len(), total_cw * 8);

        let mut interleaved = Vec::with_capacity(total_cw);
        for chunk in bits.chunks(8) {
            let mut byte = 0u8;
            for &b in chunk {
                byte = (byte << 1) | u8::from(b);
            }
            interleaved.push(byte);
        }

        // De-interleave data & EC blocks and verify ALL RS syndromes == 0
        let total_data_cw = spec.num_blocks * spec.data_cw_per_block;
        let mut data_blocks = vec![vec![0u8; spec.data_cw_per_block]; spec.num_blocks];
        let mut ec_blocks = vec![vec![0u8; spec.ec_cw_per_block]; spec.num_blocks];
        let mut pos = 0usize;
        for i in 0..spec.data_cw_per_block {
            for b in 0..spec.num_blocks {
                data_blocks[b][i] = interleaved[pos];
                pos += 1;
            }
        }
        for i in 0..spec.ec_cw_per_block {
            for b in 0..spec.num_blocks {
                ec_blocks[b][i] = interleaved[pos];
                pos += 1;
            }
        }
        assert_eq!(pos, total_cw);

        let mut data_stream = Vec::with_capacity(total_data_cw);
        for b in 0..spec.num_blocks {
            let mut block = data_blocks[b].clone();
            block.extend_from_slice(&ec_blocks[b]);
            for root_exp in 0..spec.ec_cw_per_block {
                assert_eq!(
                    eval_poly_gf(&block, gf_pow2(root_exp)),
                    0,
                    "RS syndrome != 0 for v{} block {b} root {root_exp}",
                    qr.version
                );
            }
            data_stream.extend_from_slice(&data_blocks[b]);
        }

        // Decode byte-mode header + payload
        let mode = (data_stream[0] >> 4) & 0x0F;
        assert_eq!(mode, 0b0100, "must be Byte mode");
        let len = (((data_stream[0] & 0x0F) as usize) << 4) | ((data_stream[1] >> 4) as usize);
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let hi = data_stream[1 + i] & 0x0F;
            let lo = (data_stream[2 + i] >> 4) & 0x0F;
            out.push((hi << 4) | lo);
        }
        out
    }

    #[test]
    fn format_info_matches_iso_reference_vectors() {
        assert_eq!(format_info_bits(0), 0x5412); // EC M, mask 0
                                                 // EC M, mask 5: 0b00101 = 5 -> shifted 0x1400
        let fmt5 = format_info_bits(5);
        assert_eq!(bch_remainder(fmt5 ^ FORMAT_MASK), 0);
        assert_eq!((fmt5 ^ FORMAT_MASK) >> 10, 0b00101);
    }

    #[test]
    fn roundtrip_iso_decode_and_rs_syndromes_versions_1_to_6() {
        let cases: &[(u8, &[u8])] = &[
            (1, b"1234567890"),
            (2, b"http://10.0.0.5:8788/!"),
            (3, b"http://192.168.100.254:8788/"),
            (4, &[b'A'; 50]),
            (5, &[b'Z'; 75]),
            (6, &[b'Q'; 100]),
        ];
        for &(expected_ver, payload) in cases {
            let qr = encode_bytes(payload).expect("encode ok");
            assert_eq!(qr.version, expected_ver);
            let decoded = decode_and_verify_iso(&qr);
            assert_eq!(
                decoded.as_slice(),
                payload,
                "roundtrip failed for v{expected_ver}"
            );
        }
    }

    #[test]
    fn rejects_oversized_payload_and_renders_offline_svg() {
        assert!(encode_bytes(&[b'x'; MAX_BYTES + 1]).is_err());
        let svg = render_svg("http://192.168.1.10:8788/", 4).expect("svg ok");
        assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 33 33""#));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("<path fill=\"#0f172a\" d=\"M4,4h7"));
        assert!(!svg.contains("http://192.168.1.10"));
        assert!(!svg.contains("https://"));
    }
}
