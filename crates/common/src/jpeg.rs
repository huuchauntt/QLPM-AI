//! Pure-Rust, zero-dependency Baseline DCT JPEG codec (ITU-T T.81).
//! - Encoder: YCbCr 4:2:0 with AAN Fast 1D DCT (`encode_rgb_to_jpeg`, `encode_rgb_to_jpeg_into`,
//!   `encode_bgra_to_jpeg_into`) for compact, low-CPU classroom streaming.
//! - Decoder: Baseline DCT JFIF (`SOF0`, 8-bit, 3-component YCbCr 4:4:4 / 4:2:2 / 4:2:0) to BGRA
//!   (`decode_jpeg_to_bgra`, `decode_jpeg_to_bgra_into`) with strict size bounds and no panics.

use std::f32::consts::PI;
use std::sync::OnceLock;

/// Maximum decoded image dimension on either axis (anti-OOM guard).
const MAX_DECODE_DIM: usize = 4096;
/// Maximum total decoded pixel count (`4096 * 4096`).
const MAX_DECODE_PIXELS: usize = 16_777_216;

/// Maps zigzag index `k` (0..64) -> natural 8x8 index `row * 8 + col`.
const ZIGZAG_TO_NATURAL: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// AAN scale factors (`s[0] = 1.0`, `s[k] = cos(k * pi / 16) * sqrt(2)`).
const AAN_SCALE: [f32; 8] = [
    1.0,
    1.387039845,
    1.306562965,
    1.175875602,
    1.0,
    0.785694958,
    0.541196100,
    0.275899379,
];

/// Standard ITU-T T.81 Annex K.1 luminance quantization table (natural order).
const STD_QUANT_LUMA: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/// Standard ITU-T T.81 Annex K.1 chrominance quantization table (natural order).
const STD_QUANT_CHROMA: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

// Standard ITU-T T.81 Annex K.3 Huffman tables (counts for bit lengths 1..=16).
const STD_DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const STD_DC_LUMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const STD_DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const STD_DC_CHROMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const STD_AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const STD_AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const STD_AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const STD_AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

#[derive(Clone, Copy)]
struct HuffCode {
    code: u16,
    len: u8,
}

struct HuffTables {
    dc_luma: [HuffCode; 256],
    dc_chroma: [HuffCode; 256],
    ac_luma: [HuffCode; 256],
    ac_chroma: [HuffCode; 256],
    dct_basis: [[f32; 8]; 8],
}

fn build_huff_table(bits: &[u8; 16], vals: &[u8]) -> [HuffCode; 256] {
    let mut table = [HuffCode { code: 0, len: 0 }; 256];
    let mut code: u16 = 0;
    let mut idx = 0usize;
    for (len_minus_1, &count) in bits.iter().enumerate() {
        let len = (len_minus_1 + 1) as u8;
        for _ in 0..count {
            let sym = vals[idx] as usize;
            table[sym] = HuffCode { code, len };
            code += 1;
            idx += 1;
        }
        code <<= 1;
    }
    table
}

fn build_dct_basis() -> [[f32; 8]; 8] {
    let mut basis = [[0.0f32; 8]; 8];
    for u in 0..8 {
        let cu = if u == 0 { 1.0 / 2.0f32.sqrt() } else { 1.0 };
        for x in 0..8 {
            basis[u][x] = 0.5 * cu * (((2 * x + 1) * u) as f32 * PI / 16.0).cos();
        }
    }
    basis
}

fn tables() -> &'static HuffTables {
    static TABLES: OnceLock<HuffTables> = OnceLock::new();
    TABLES.get_or_init(|| HuffTables {
        dc_luma: build_huff_table(&STD_DC_LUMA_BITS, &STD_DC_LUMA_VALS),
        dc_chroma: build_huff_table(&STD_DC_CHROMA_BITS, &STD_DC_CHROMA_VALS),
        ac_luma: build_huff_table(&STD_AC_LUMA_BITS, &STD_AC_LUMA_VALS),
        ac_chroma: build_huff_table(&STD_AC_CHROMA_BITS, &STD_AC_CHROMA_VALS),
        dct_basis: build_dct_basis(),
    })
}

fn scale_quant_table_zigzag(base_natural: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = quality.clamp(1, 100) as i32;
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out_zz = [0u8; 64];
    for k in 0..64 {
        let nat = base_natural[ZIGZAG_TO_NATURAL[k]] as i32;
        let scaled = (nat * scale + 50) / 100;
        out_zz[k] = scaled.clamp(1, 255) as u8;
    }
    out_zz
}

fn build_aan_inv_quant_zz(q_zz: &[u8; 64]) -> [f32; 64] {
    let mut inv_q = [0.0f32; 64];
    for k in 0..64 {
        let nat = ZIGZAG_TO_NATURAL[k];
        let v = nat / 8;
        let u = nat % 8;
        inv_q[k] = 1.0 / (8.0 * AAN_SCALE[u] * AAN_SCALE[v] * q_zz[k] as f32);
    }
    inv_q
}

struct BitWriter<'a> {
    buf: &'a mut Vec<u8>,
    bit_buf: u64,
    bit_count: u8,
}

impl<'a> BitWriter<'a> {
    fn new(buf: &'a mut Vec<u8>, min_cap: usize) -> Self {
        buf.clear();
        if buf.capacity() < min_cap {
            buf.reserve(min_cap - buf.capacity());
        }
        Self {
            buf,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, val: u16, len: u8) {
        if len == 0 {
            return;
        }
        self.bit_buf = (self.bit_buf << len) | (u64::from(val) & ((1u64 << len) - 1));
        self.bit_count += len;
        while self.bit_count >= 8 {
            self.bit_count -= 8;
            let byte = ((self.bit_buf >> self.bit_count) & 0xFF) as u8;
            self.buf.push(byte);
            if byte == 0xFF {
                self.buf.push(0x00); // JPEG byte-stuffing
            }
        }
    }

    fn flush_pad_ones(&mut self) {
        if self.bit_count > 0 {
            let pad = 8 - self.bit_count;
            let byte = (((self.bit_buf << pad) | ((1u64 << pad) - 1)) & 0xFF) as u8;
            self.buf.push(byte);
            if byte == 0xFF {
                self.buf.push(0x00);
            }
            self.bit_buf = 0;
            self.bit_count = 0;
        }
    }
}

#[inline]
fn magnitude_bits(val: i32) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    let abs = val.unsigned_abs();
    let cat = (32 - abs.leading_zeros()) as u8;
    let bits = if val > 0 {
        val as u16
    } else {
        (val + (1 << cat) - 1) as u16
    };
    (cat, bits)
}

/// In-place 1D AAN Forward DCT (IJG `jfdctflt.c`).
#[inline]
fn aan_fdct_1d(d: &mut [f32; 8]) {
    let tmp0 = d[0] + d[7];
    let tmp7 = d[0] - d[7];
    let tmp1 = d[1] + d[6];
    let tmp6 = d[1] - d[6];
    let tmp2 = d[2] + d[5];
    let tmp5 = d[2] - d[5];
    let tmp3 = d[3] + d[4];
    let tmp4 = d[3] - d[4];

    // Even part
    let tmp10 = tmp0 + tmp3;
    let tmp13 = tmp0 - tmp3;
    let tmp11 = tmp1 + tmp2;
    let tmp12 = tmp1 - tmp2;

    d[0] = tmp10 + tmp11;
    d[4] = tmp10 - tmp11;

    let z1 = (tmp12 + tmp13) * 0.707106781f32; // cos(pi/4)
    d[2] = tmp13 + z1;
    d[6] = tmp13 - z1;

    // Odd part
    let o10 = tmp4 + tmp5;
    let o11 = tmp5 + tmp6;
    let o12 = tmp6 + tmp7;

    let z5 = (o10 - o12) * 0.382683433f32; // cos(3*pi/8)
    let z2 = 0.541196100f32 * o10 + z5; // c2 - c6
    let z4 = 1.306562965f32 * o12 + z5; // c2 + c6
    let z3 = o11 * 0.707106781f32; // cos(pi/4)

    let z11 = tmp7 + z3;
    let z13 = tmp7 - z3;

    d[5] = z13 + z2;
    d[3] = z13 - z2;
    d[1] = z11 + z4;
    d[7] = z11 - z4;
}

/// In-place 2D AAN Forward DCT over an 8x8 block.
fn aan_fdct_2d(block: &mut [f32; 64]) {
    // 1D DCT on rows
    for y in 0..8 {
        let off = y * 8;
        let mut row = [
            block[off],
            block[off + 1],
            block[off + 2],
            block[off + 3],
            block[off + 4],
            block[off + 5],
            block[off + 6],
            block[off + 7],
        ];
        aan_fdct_1d(&mut row);
        block[off..off + 8].copy_from_slice(&row);
    }
    // 1D DCT on columns
    for x in 0..8 {
        let mut col = [
            block[x],
            block[8 + x],
            block[16 + x],
            block[24 + x],
            block[32 + x],
            block[40 + x],
            block[48 + x],
            block[56 + x],
        ];
        aan_fdct_1d(&mut col);
        block[x] = col[0];
        block[8 + x] = col[1];
        block[16 + x] = col[2];
        block[24 + x] = col[3];
        block[32 + x] = col[4];
        block[40 + x] = col[5];
        block[48 + x] = col[6];
        block[56 + x] = col[7];
    }
}

fn fdct_and_quantize_aan(block: &mut [f32; 64], inv_q_zz: &[f32; 64], out_zz: &mut [i32; 64]) {
    aan_fdct_2d(block);
    // Zigzag & quantize (clamped to [-1023, 1023] so DC diff fits cat<=11 and AC fits cat<=10)
    for k in 0..64 {
        let q = block[ZIGZAG_TO_NATURAL[k]] * inv_q_zz[k];
        out_zz[k] = (q.round() as i32).clamp(-1023, 1023);
    }
}

fn encode_block(
    bw: &mut BitWriter<'_>,
    zz: &[i32; 64],
    prev_dc: &mut i32,
    dc_table: &[HuffCode; 256],
    ac_table: &[HuffCode; 256],
) {
    // DC coefficient (differential)
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = magnitude_bits(diff);
    let hc = dc_table[dc_cat as usize];
    bw.write_bits(hc.code, hc.len);
    if dc_cat > 0 {
        bw.write_bits(dc_bits, dc_cat);
    }

    // Find last non-zero AC coefficient
    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }

    let mut zero_run = 0u8;
    for &coef in &zz[1..=last_nz] {
        if coef == 0 {
            zero_run += 1;
            if zero_run == 16 {
                let zrl = ac_table[0xF0];
                bw.write_bits(zrl.code, zrl.len);
                zero_run = 0;
            }
        } else {
            let (cat, bits) = magnitude_bits(coef);
            let sym = ((zero_run << 4) | cat) as usize;
            let ac_hc = ac_table[sym];
            bw.write_bits(ac_hc.code, ac_hc.len);
            bw.write_bits(bits, cat);
            zero_run = 0;
        }
    }

    if last_nz < 63 {
        let eob = ac_table[0x00];
        bw.write_bits(eob.code, eob.len);
    }
}

fn write_dqt(out: &mut Vec<u8>, id: u8, table_zz: &[u8; 64]) {
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, id]);
    out.extend_from_slice(table_zz);
}

fn write_dht(out: &mut Vec<u8>, class_and_id: u8, bits: &[u8; 16], vals: &[u8]) {
    let len = (2 + 1 + 16 + vals.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(class_and_id);
    out.extend_from_slice(bits);
    out.extend_from_slice(vals);
}

/// Internal generic YCbCr 4:2:0 Baseline DCT JPEG encoder reusing `out`.
/// `read_rgb(px, py) -> (r, g, b)` reads top-down pixel coordinates already clamped to bounds.
fn encode_420_into<F>(width: u16, height: u16, quality: u8, out: &mut Vec<u8>, read_rgb: F)
where
    F: Fn(usize, usize) -> (f32, f32, f32),
{
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        out.clear();
        return;
    }

    let tbl = tables();
    let q_luma_zz = scale_quant_table_zigzag(&STD_QUANT_LUMA, quality);
    let q_chroma_zz = scale_quant_table_zigzag(&STD_QUANT_CHROMA, quality);
    let inv_q_luma = build_aan_inv_quant_zz(&q_luma_zz);
    let inv_q_chroma = build_aan_inv_quant_zz(&q_chroma_zz);

    let mut bw = BitWriter::new(out, (w * h / 3).max(1024));
    // SOI
    bw.buf.extend_from_slice(&[0xFF, 0xD8]);
    // APP0 (JFIF 1.01)
    bw.buf.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01,
        0x00, // aspect ratio units = none
        0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ]);
    // DQT (Y = 0, C = 1)
    write_dqt(bw.buf, 0, &q_luma_zz);
    write_dqt(bw.buf, 1, &q_chroma_zz);
    // SOF0 (Baseline DCT, 8-bit, 3 components, YCbCr 4:2:0)
    bw.buf.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    bw.buf.extend_from_slice(&height.to_be_bytes());
    bw.buf.extend_from_slice(&width.to_be_bytes());
    bw.buf.extend_from_slice(&[
        3, 1, 0x22, 0, // Y: 2x2 sampling, quant table 0
        2, 0x11, 1, // Cb: 1x1 sampling, quant table 1
        3, 0x11, 1, // Cr: 1x1 sampling, quant table 1
    ]);
    // DHT
    write_dht(bw.buf, 0x00, &STD_DC_LUMA_BITS, &STD_DC_LUMA_VALS);
    write_dht(bw.buf, 0x10, &STD_AC_LUMA_BITS, &STD_AC_LUMA_VALS);
    write_dht(bw.buf, 0x01, &STD_DC_CHROMA_BITS, &STD_DC_CHROMA_VALS);
    write_dht(bw.buf, 0x11, &STD_AC_CHROMA_BITS, &STD_AC_CHROMA_VALS);
    // SOS
    bw.buf.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, // Y: DC 0, AC 0
        2, 0x11, // Cb: DC 1, AC 1
        3, 0x11, // Cr: DC 1, AC 1
        0x00, 0x3F, 0x00,
    ]);

    let mut y_blocks = [[0.0f32; 64]; 4];
    let mut cb_block = [0.0f32; 64];
    let mut cr_block = [0.0f32; 64];
    let mut zz = [0i32; 64];
    let mut prev_dc_y = 0i32;
    let mut prev_dc_cb = 0i32;
    let mut prev_dc_cr = 0i32;

    let mut by = 0usize;
    while by < h {
        let mut bx = 0usize;
        while bx < w {
            // Fill 4 Y blocks (TL, TR, BL, BR) and average 2x2 chroma per 16x16 MCU
            for my in 0..8 {
                let py0 = (by + my * 2).min(h - 1);
                let py1 = (by + my * 2 + 1).min(h - 1);
                let block_row = (my / 4) * 2; // 0 = top pair, 2 = bottom pair
                let inner_y = (my * 2) % 8;
                for mx in 0..8 {
                    let px0 = (bx + mx * 2).min(w - 1);
                    let px1 = (bx + mx * 2 + 1).min(w - 1);
                    let block_col = mx / 4; // 0 = left, 1 = right
                    let inner_x = (mx * 2) % 8;
                    let yb = &mut y_blocks[block_row + block_col];

                    let (r00, g00, b00) = read_rgb(px0, py0);
                    let (r10, g10, b10) = read_rgb(px1, py0);
                    let (r01, g01, b01) = read_rgb(px0, py1);
                    let (r11, g11, b11) = read_rgb(px1, py1);

                    yb[inner_y * 8 + inner_x] = 0.299 * r00 + 0.587 * g00 + 0.114 * b00 - 128.0;
                    yb[inner_y * 8 + inner_x + 1] = 0.299 * r10 + 0.587 * g10 + 0.114 * b10 - 128.0;
                    yb[(inner_y + 1) * 8 + inner_x] =
                        0.299 * r01 + 0.587 * g01 + 0.114 * b01 - 128.0;
                    yb[(inner_y + 1) * 8 + inner_x + 1] =
                        0.299 * r11 + 0.587 * g11 + 0.114 * b11 - 128.0;

                    let r_avg = 0.25 * (r00 + r10 + r01 + r11);
                    let g_avg = 0.25 * (g00 + g10 + g01 + g11);
                    let b_avg = 0.25 * (b00 + b10 + b01 + b11);
                    let c_idx = my * 8 + mx;
                    cb_block[c_idx] = -0.168736 * r_avg - 0.331264 * g_avg + 0.5 * b_avg;
                    cr_block[c_idx] = 0.5 * r_avg - 0.418688 * g_avg - 0.081312 * b_avg;
                }
            }

            for yb in &mut y_blocks {
                fdct_and_quantize_aan(yb, &inv_q_luma, &mut zz);
                encode_block(&mut bw, &zz, &mut prev_dc_y, &tbl.dc_luma, &tbl.ac_luma);
            }
            fdct_and_quantize_aan(&mut cb_block, &inv_q_chroma, &mut zz);
            encode_block(
                &mut bw,
                &zz,
                &mut prev_dc_cb,
                &tbl.dc_chroma,
                &tbl.ac_chroma,
            );
            fdct_and_quantize_aan(&mut cr_block, &inv_q_chroma, &mut zz);
            encode_block(
                &mut bw,
                &zz,
                &mut prev_dc_cr,
                &tbl.dc_chroma,
                &tbl.ac_chroma,
            );

            bx += 16;
        }
        by += 16;
    }

    bw.flush_pad_ones();
    // EOI
    bw.buf.extend_from_slice(&[0xFF, 0xD9]);
}

/// Encode a tightly-packed 24-bit RGB buffer (`width * height * 3` bytes, top-down)
/// into a valid Baseline DCT JFIF JPEG (YCbCr 4:2:0, AAN Fast DCT), reusing `out`.
pub fn encode_rgb_to_jpeg_into(
    width: u16,
    height: u16,
    rgb: &[u8],
    quality: u8,
    out: &mut Vec<u8>,
) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        out.clear();
        return;
    }
    encode_420_into(width, height, quality, out, |x, y| {
        let off = (y * w + x) * 3;
        (rgb[off] as f32, rgb[off + 1] as f32, rgb[off + 2] as f32)
    });
}

/// Encode a tightly-packed 24-bit RGB buffer into a newly allocated JPEG byte vector.
pub fn encode_rgb_to_jpeg(width: u16, height: u16, rgb: &[u8], quality: u8) -> Vec<u8> {
    let mut out = Vec::new();
    encode_rgb_to_jpeg_into(width, height, rgb, quality, &mut out);
    out
}

/// Encode a tightly-packed 32-bit top-down BGRA buffer (`width * height * 4` bytes,
/// e.g. straight from Windows `CreateDIBSection`) into Baseline DCT JFIF JPEG (YCbCr 4:2:0),
/// reusing `out` without allocating an intermediate RGB buffer.
pub fn encode_bgra_to_jpeg_into(
    width: u16,
    height: u16,
    bgra: &[u8],
    quality: u8,
    out: &mut Vec<u8>,
) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        out.clear();
        return;
    }
    encode_420_into(width, height, quality, out, |x, y| {
        let off = (y * w + x) * 4;
        (bgra[off + 2] as f32, bgra[off + 1] as f32, bgra[off] as f32)
    });
}

// ---------------------------------------------------------------------------
// Baseline DCT JPEG decoder (pure Rust, zero deps, safe bounds)
// ---------------------------------------------------------------------------

/// Decoded image buffer in top-down 32-bit BGRA layout (`alpha = 255`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u16,
    pub height: u16,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
struct DecodeHuffTable {
    /// Fast 8-bit prefix lookup: `(symbol, bit_len)` when `bit_len != 0`.
    fast: [(u8, u8); 256],
    /// Canonical tables for codes of length `1..=16` (indexed by `len`).
    min_code: [i32; 17],
    max_code: [i32; 17],
    val_ptr: [usize; 17],
    vals: Vec<u8>,
}

impl DecodeHuffTable {
    fn from_bits_vals(bits: &[u8; 16], vals: Vec<u8>) -> Result<Self, String> {
        let total: usize = bits.iter().map(|&b| b as usize).sum();
        if total > 256 || total != vals.len() {
            return Err("Bảng Huffman JPEG không hợp lệ".to_string());
        }
        let mut fast = [(0u8, 0u8); 256];
        let mut min_code = [0i32; 17];
        let mut max_code = [-1i32; 17];
        let mut val_ptr = [0usize; 17];
        let mut code: i32 = 0;
        let mut idx = 0usize;
        for len in 1..=16usize {
            let count = bits[len - 1] as usize;
            if count > 0 {
                val_ptr[len] = idx;
                min_code[len] = code;
                for i in 0..count {
                    let sym = vals[idx + i];
                    if len <= 8 {
                        let shift = 8 - len;
                        let start = (code as usize) << shift;
                        let end = start + (1usize << shift);
                        for entry in &mut fast[start..end] {
                            *entry = (sym, len as u8);
                        }
                    }
                    code += 1;
                }
                max_code[len] = code - 1;
                idx += count;
            }
            code <<= 1;
        }
        Ok(Self {
            fast,
            min_code,
            max_code,
            val_ptr,
            vals,
        })
    }
}

#[derive(Clone, Copy)]
struct FrameComponent {
    id: u8,
    h_samp: u8,
    v_samp: u8,
    quant_id: u8,
    dc_table_id: u8,
    ac_table_id: u8,
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_count: u8,
    hit_marker: Option<u8>,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Self {
            data,
            pos: start,
            bit_buf: 0,
            bit_count: 0,
            hit_marker: None,
        }
    }

    #[inline]
    fn fill(&mut self, min_bits: u8) {
        while self.bit_count < min_bits && self.hit_marker.is_none() {
            if self.pos >= self.data.len() {
                break;
            }
            let byte = self.data[self.pos];
            self.pos += 1;
            if byte == 0xFF {
                if self.pos >= self.data.len() {
                    self.hit_marker = Some(0xD9);
                    break;
                }
                let mut next = self.data[self.pos];
                self.pos += 1;
                if next == 0x00 {
                    // Stuffed literal 0xFF
                    self.bit_buf = (self.bit_buf << 8) | 0xFF;
                    self.bit_count += 8;
                } else {
                    while next == 0xFF && self.pos < self.data.len() {
                        next = self.data[self.pos];
                        self.pos += 1;
                    }
                    self.hit_marker = Some(next);
                    break;
                }
            } else {
                self.bit_buf = (self.bit_buf << 8) | u64::from(byte);
                self.bit_count += 8;
            }
        }
    }

    #[inline]
    fn read_bits(&mut self, n: u8) -> Result<u16, String> {
        if n == 0 {
            return Ok(0);
        }
        self.fill(n);
        if self.bit_count < n {
            return Err("Dữ liệu bit JPEG bị cắt cụt".to_string());
        }
        self.bit_count -= n;
        Ok(((self.bit_buf >> self.bit_count) & ((1u64 << n) - 1)) as u16)
    }

    #[inline]
    fn decode_huff(&mut self, tbl: &DecodeHuffTable) -> Result<u8, String> {
        self.fill(16);
        if self.bit_count >= 8 {
            let peek = ((self.bit_buf >> (self.bit_count - 8)) & 0xFF) as usize;
            let (sym, len) = tbl.fast[peek];
            if len != 0 {
                self.bit_count -= len;
                return Ok(sym);
            }
        }
        let mut code: i32 = 0;
        for len in 1..=16usize {
            let bit = self.read_bits(1)? as i32;
            code = (code << 1) | bit;
            if tbl.max_code[len] >= 0 && code <= tbl.max_code[len] {
                let offset = (code - tbl.min_code[len]) as usize;
                let idx = tbl.val_ptr[len] + offset;
                return tbl
                    .vals
                    .get(idx)
                    .copied()
                    .ok_or_else(|| "Chỉ số Huffman vượt biên".to_string());
            }
        }
        Err("Mã Huffman JPEG không hợp lệ".to_string())
    }

    fn consume_restart_marker(&mut self) -> Result<(), String> {
        self.bit_buf = 0;
        self.bit_count = 0;
        if let Some(m) = self.hit_marker.take() {
            if (0xD0..=0xD7).contains(&m) {
                return Ok(());
            }
            return Err(format!("Marker restart JPEG không mong đợi: 0xFF{m:02X}"));
        }
        while self.pos < self.data.len() && self.data[self.pos] == 0xFF {
            let mut p = self.pos + 1;
            while p < self.data.len() && self.data[p] == 0xFF {
                p += 1;
            }
            if p >= self.data.len() {
                break;
            }
            let m = self.data[p];
            if (0xD0..=0xD7).contains(&m) {
                self.pos = p + 1;
                return Ok(());
            }
            if m == 0x00 {
                self.pos = p + 1;
                continue;
            }
            return Err(format!("Thiếu restart marker JPEG, gặp 0xFF{m:02X}"));
        }
        Ok(())
    }
}

#[inline]
fn extend_sign(val: u16, bits: u8) -> i32 {
    if bits == 0 {
        return 0;
    }
    let threshold = 1i32 << (bits - 1);
    let v = val as i32;
    if v < threshold {
        v - ((1i32 << bits) - 1)
    } else {
        v
    }
}

fn idct_2d(zz_dequant: &[f32; 64], basis: &[[f32; 8]; 8], out_block: &mut [f32; 64]) {
    let mut nat = [0.0f32; 64];
    for k in 0..64 {
        nat[ZIGZAG_TO_NATURAL[k]] = zz_dequant[k];
    }
    let mut tmp = [0.0f32; 64];
    // 1D IDCT on rows: tmp[y, x] = sum_u nat[y, u] * basis[u][x]
    for y in 0..8 {
        let row = y * 8;
        for x in 0..8 {
            let mut sum = 0.0f32;
            for u in 0..8 {
                sum += nat[row + u] * basis[u][x];
            }
            tmp[row + x] = sum;
        }
    }
    // 1D IDCT on columns: out[y, x] = sum_v tmp[v, x] * basis[v][y] + 128
    for y in 0..8 {
        let row = y * 8;
        for x in 0..8 {
            let mut sum = 0.0f32;
            for v in 0..8 {
                sum += tmp[v * 8 + x] * basis[v][y];
            }
            out_block[row + x] = sum;
        }
    }
}

fn decode_block(
    br: &mut JpegBitReader<'_>,
    dc_tbl: &DecodeHuffTable,
    ac_tbl: &DecodeHuffTable,
    quant_zz: &[u8; 64],
    basis: &[[f32; 8]; 8],
    prev_dc: &mut i32,
    out_block: &mut [f32; 64],
) -> Result<(), String> {
    let mut zz = [0.0f32; 64];

    // DC coefficient
    let dc_cat = br.decode_huff(dc_tbl)?;
    if dc_cat > 11 {
        return Err("Giá trị category DC JPEG không hợp lệ".to_string());
    }
    let dc_bits = br.read_bits(dc_cat)?;
    let dc_diff = extend_sign(dc_bits, dc_cat);
    *prev_dc = prev_dc.wrapping_add(dc_diff);
    zz[0] = (*prev_dc as f32) * (quant_zz[0] as f32);

    // AC coefficients
    let mut k = 1usize;
    while k < 64 {
        let sym = br.decode_huff(ac_tbl)?;
        if sym == 0x00 {
            break; // EOB
        }
        let run = (sym >> 4) as usize;
        let cat = sym & 0x0F;
        if sym == 0xF0 {
            k += 16;
            if k > 64 {
                return Err("ZRL vượt biên block JPEG".to_string());
            }
            continue;
        }
        if cat > 10 {
            return Err("Giá trị category AC JPEG không hợp lệ".to_string());
        }
        k += run;
        if k >= 64 {
            return Err("Chỉ số AC vượt biên block JPEG".to_string());
        }
        let ac_bits = br.read_bits(cat)?;
        let ac_val = extend_sign(ac_bits, cat);
        zz[k] = (ac_val as f32) * (quant_zz[k] as f32);
        k += 1;
    }

    idct_2d(&zz, basis, out_block);
    Ok(())
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn read_be_u16(data: &[u8], pos: usize) -> Result<u16, String> {
    let bytes = data
        .get(pos..pos + 2)
        .ok_or_else(|| "Thiếu byte header JPEG".to_string())?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// Decode a Baseline DCT JPEG (`SOF0`, 8-bit, 3-component YCbCr) into `out_bgra` (top-down BGRA,
/// `A = 255`), returning `(width, height)`.
pub fn decode_jpeg_to_bgra_into(jpeg: &[u8], out_bgra: &mut Vec<u8>) -> Result<(u16, u16), String> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return Err("Không phải định dạng JPEG hợp lệ (thiếu SOI)".to_string());
    }

    let mut quant_tables: [Option<[u8; 64]>; 4] = [None, None, None, None];
    let mut dc_tables: [Option<DecodeHuffTable>; 4] = [None, None, None, None];
    let mut ac_tables: [Option<DecodeHuffTable>; 4] = [None, None, None, None];
    let mut width: u16 = 0;
    let mut height: u16 = 0;
    let mut components: Vec<FrameComponent> = Vec::new();
    let mut restart_interval: usize = 0;
    let mut sos_data_start: Option<usize> = None;

    let mut pos = 2usize;
    while pos < jpeg.len() {
        if jpeg[pos] != 0xFF {
            return Err("Marker JPEG bị lệch hoặc hỏng".to_string());
        }
        while pos < jpeg.len() && jpeg[pos] == 0xFF {
            pos += 1;
        }
        if pos >= jpeg.len() {
            return Err("JPEG bị cắt cụt tại marker".to_string());
        }
        let marker = jpeg[pos];
        pos += 1;

        match marker {
            0xD9 => return Err("JPEG kết thúc trước dữ liệu ảnh (EOI sớm)".to_string()),
            0x01 | 0xD0..=0xD7 => continue,
            0xDB => {
                // DQT
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len < 2 || pos + seg_len > jpeg.len() {
                    return Err("Segment DQT JPEG không hợp lệ".to_string());
                }
                let end = pos + seg_len;
                let mut p = pos + 2;
                while p < end {
                    let info = jpeg[p];
                    p += 1;
                    let precision = info >> 4;
                    let id = (info & 0x0F) as usize;
                    if precision != 0 || id >= 4 {
                        return Err("Chỉ hỗ trợ bảng lượng tử JPEG 8-bit (ID 0..3)".to_string());
                    }
                    if p + 64 > end {
                        return Err("Bảng lượng tử DQT bị cắt cụt".to_string());
                    }
                    let mut qt = [0u8; 64];
                    qt.copy_from_slice(&jpeg[p..p + 64]);
                    quant_tables[id] = Some(qt);
                    p += 64;
                }
                pos = end;
            }
            0xC4 => {
                // DHT
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len < 2 || pos + seg_len > jpeg.len() {
                    return Err("Segment DHT JPEG không hợp lệ".to_string());
                }
                let end = pos + seg_len;
                let mut p = pos + 2;
                while p < end {
                    if p + 17 > end {
                        return Err("Bảng Huffman DHT bị cắt cụt".to_string());
                    }
                    let info = jpeg[p];
                    p += 1;
                    let class = info >> 4;
                    let id = (info & 0x0F) as usize;
                    if class > 1 || id >= 4 {
                        return Err("ID bảng Huffman DHT không hợp lệ".to_string());
                    }
                    let mut bits = [0u8; 16];
                    bits.copy_from_slice(&jpeg[p..p + 16]);
                    p += 16;
                    let val_count: usize = bits.iter().map(|&b| b as usize).sum();
                    if p + val_count > end {
                        return Err("Giá trị Huffman DHT bị cắt cụt".to_string());
                    }
                    let vals = jpeg[p..p + val_count].to_vec();
                    p += val_count;
                    let tbl = DecodeHuffTable::from_bits_vals(&bits, vals)?;
                    if class == 0 {
                        dc_tables[id] = Some(tbl);
                    } else {
                        ac_tables[id] = Some(tbl);
                    }
                }
                pos = end;
            }
            0xC0 => {
                // SOF0 (Baseline DCT)
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len < 8 || pos + seg_len > jpeg.len() {
                    return Err("Segment SOF0 JPEG không hợp lệ".to_string());
                }
                let precision = jpeg[pos + 2];
                height = read_be_u16(jpeg, pos + 3)?;
                width = read_be_u16(jpeg, pos + 5)?;
                let n_comp = jpeg[pos + 7] as usize;
                if precision != 8 || n_comp != 3 || seg_len != 8 + n_comp * 3 {
                    return Err("Chỉ hỗ trợ JPEG Baseline DCT 8-bit 3 kênh YCbCr".to_string());
                }
                let w = width as usize;
                let h = height as usize;
                if w == 0
                    || h == 0
                    || w > MAX_DECODE_DIM
                    || h > MAX_DECODE_DIM
                    || w * h > MAX_DECODE_PIXELS
                {
                    return Err(format!(
                        "Kích thước ảnh JPEG ngoài giới hạn cho phép: {w}x{h}"
                    ));
                }
                components.clear();
                for i in 0..n_comp {
                    let base = pos + 8 + i * 3;
                    let id = jpeg[base];
                    let samp = jpeg[base + 1];
                    let h_samp = samp >> 4;
                    let v_samp = samp & 0x0F;
                    let quant_id = jpeg[base + 2];
                    if h_samp == 0 || h_samp > 2 || v_samp == 0 || v_samp > 2 || quant_id >= 4 {
                        return Err("Tham số lấy mẫu JPEG không được hỗ trợ".to_string());
                    }
                    components.push(FrameComponent {
                        id,
                        h_samp,
                        v_samp,
                        quant_id,
                        dc_table_id: 0,
                        ac_table_id: 0,
                    });
                }
                pos += seg_len;
            }
            0xDD => {
                // DRI
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len != 4 || pos + seg_len > jpeg.len() {
                    return Err("Segment DRI JPEG không hợp lệ".to_string());
                }
                restart_interval = read_be_u16(jpeg, pos + 2)? as usize;
                pos += seg_len;
            }
            0xDA => {
                // SOS
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len < 6 || pos + seg_len > jpeg.len() {
                    return Err("Segment SOS JPEG không hợp lệ".to_string());
                }
                if width == 0 || components.len() != 3 {
                    return Err("Thiếu SOF0 trước SOS trong JPEG".to_string());
                }
                let n_comp = jpeg[pos + 2] as usize;
                if n_comp != 3 || seg_len != 6 + n_comp * 2 {
                    return Err("Segment SOS không khớp 3 kênh YCbCr".to_string());
                }
                for i in 0..n_comp {
                    let comp_id = jpeg[pos + 3 + i * 2];
                    let td_ta = jpeg[pos + 4 + i * 2];
                    let dc_id = td_ta >> 4;
                    let ac_id = td_ta & 0x0F;
                    if dc_id >= 4 || ac_id >= 4 {
                        return Err("ID bảng Huffman trong SOS không hợp lệ".to_string());
                    }
                    let comp = components
                        .iter_mut()
                        .find(|c| c.id == comp_id)
                        .ok_or_else(|| "Kênh SOS không tồn tại trong SOF0".to_string())?;
                    comp.dc_table_id = dc_id;
                    comp.ac_table_id = ac_id;
                }
                sos_data_start = Some(pos + seg_len);
                break;
            }
            0xC1..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(format!(
                    "Không hỗ trợ chế độ nén JPEG marker 0xFF{marker:02X} (chỉ Baseline SOF0)"
                ));
            }
            _ => {
                // Skip APPn, COM, and other length-prefixed segments
                let seg_len = read_be_u16(jpeg, pos)? as usize;
                if seg_len < 2 || pos + seg_len > jpeg.len() {
                    return Err(format!("Segment JPEG 0xFF{marker:02X} bị cắt cụt"));
                }
                pos += seg_len;
            }
        }
    }

    let data_start =
        sos_data_start.ok_or_else(|| "Thiếu dữ liệu ảnh SOS trong JPEG".to_string())?;
    let max_h = components
        .iter()
        .map(|c| c.h_samp as usize)
        .max()
        .unwrap_or(1);
    let max_v = components
        .iter()
        .map(|c| c.v_samp as usize)
        .max()
        .unwrap_or(1);
    let mcu_w = max_h * 8;
    let mcu_h = max_v * 8;
    let w = width as usize;
    let h = height as usize;
    let mcu_cols = (w + mcu_w - 1) / mcu_w;
    let mcu_rows = (h + mcu_h - 1) / mcu_h;

    for c in &components {
        if quant_tables[c.quant_id as usize].is_none()
            || dc_tables[c.dc_table_id as usize].is_none()
            || ac_tables[c.ac_table_id as usize].is_none()
        {
            return Err("JPEG thiếu bảng lượng tử hoặc Huffman cần thiết".to_string());
        }
    }

    let basis = &tables().dct_basis;
    let mut br = JpegBitReader::new(jpeg, data_start);
    let mut prev_dc = [0i32; 3];
    let out_len = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "Tràn kích thước bộ đệm BGRA".to_string())?;
    out_bgra.resize(out_len, 255);

    // Scratch buffers per MCU (max 2x2 = 4 blocks per component).
    let mut comp_blocks = [[[0.0f32; 64]; 4]; 3];
    let mut mcu_index = 0usize;
    let total_mcus = mcu_cols * mcu_rows;

    for mcu_y in 0..mcu_rows {
        let base_y = mcu_y * mcu_h;
        for mcu_x in 0..mcu_cols {
            if restart_interval > 0 && mcu_index > 0 && mcu_index % restart_interval == 0 {
                br.consume_restart_marker()?;
                prev_dc = [0; 3];
            }
            mcu_index += 1;

            for (ci, comp) in components.iter().enumerate() {
                let qt = quant_tables[comp.quant_id as usize].as_ref().unwrap();
                let dc_tbl = dc_tables[comp.dc_table_id as usize].as_ref().unwrap();
                let ac_tbl = ac_tables[comp.ac_table_id as usize].as_ref().unwrap();
                let block_count = (comp.h_samp as usize) * (comp.v_samp as usize);
                for bi in 0..block_count {
                    decode_block(
                        &mut br,
                        dc_tbl,
                        ac_tbl,
                        qt,
                        basis,
                        &mut prev_dc[ci],
                        &mut comp_blocks[ci][bi],
                    )?;
                }
            }

            let base_x = mcu_x * mcu_w;
            let row_end = mcu_h.min(h - base_y);
            let col_end = mcu_w.min(w - base_x);
            let c0 = &components[0];
            let c1 = &components[1];
            let c2 = &components[2];

            for dy in 0..row_end {
                let py = base_y + dy;
                let row_off = py * w * 4;
                let y_by = dy * (c0.v_samp as usize) / max_v;
                let cb_by = dy * (c1.v_samp as usize) / max_v;
                let cr_by = dy * (c2.v_samp as usize) / max_v;
                for dx in 0..col_end {
                    let px = base_x + dx;
                    let y_bx = dx * (c0.h_samp as usize) / max_h;
                    let cb_bx = dx * (c1.h_samp as usize) / max_h;
                    let cr_bx = dx * (c2.h_samp as usize) / max_h;

                    let y_val = comp_blocks[0][(y_by / 8) * (c0.h_samp as usize) + (y_bx / 8)]
                        [(y_by % 8) * 8 + (y_bx % 8)]
                        + 128.0;
                    let cb_val = comp_blocks[1][(cb_by / 8) * (c1.h_samp as usize) + (cb_bx / 8)]
                        [(cb_by % 8) * 8 + (cb_bx % 8)];
                    let cr_val = comp_blocks[2][(cr_by / 8) * (c2.h_samp as usize) + (cr_bx / 8)]
                        [(cr_by % 8) * 8 + (cr_bx % 8)];

                    let r = y_val + 1.402 * cr_val;
                    let g = y_val - 0.344136 * cb_val - 0.714136 * cr_val;
                    let b = y_val + 1.772 * cb_val;

                    let off = row_off + px * 4;
                    out_bgra[off] = clamp_u8(b);
                    out_bgra[off + 1] = clamp_u8(g);
                    out_bgra[off + 2] = clamp_u8(r);
                    out_bgra[off + 3] = 255;
                }
            }
            let _ = total_mcus;
        }
    }

    Ok((width, height))
}

/// Decode a Baseline DCT JPEG into a newly allocated [`DecodedImage`].
pub fn decode_jpeg_to_bgra(jpeg: &[u8]) -> Result<DecodedImage, String> {
    let mut bgra = Vec::new();
    let (width, height) = decode_jpeg_to_bgra_into(jpeg, &mut bgra)?;
    Ok(DecodedImage {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_gradient_rgb(w: usize, h: usize) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 255) / w.max(1)) as u8;
                let g = ((y * 255) / h.max(1)) as u8;
                let b = (((x + y) * 127) / (w + h).max(1)) as u8;
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
        }
        rgb
    }

    fn synthetic_gradient_with_solid_block_bgra(w: usize, h: usize) -> Vec<u8> {
        let mut bgra = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = if x < w / 3 && y < h / 3 {
                    (32u8, 159u8, 189u8) // QLPM-AI teal solid patch
                } else {
                    (
                        ((x * 255) / w.max(1)) as u8,
                        ((y * 255) / h.max(1)) as u8,
                        (((x + y) * 127) / (w + h).max(1)) as u8,
                    )
                };
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }
        bgra
    }

    fn psnr_rgb_vs_bgra(w: usize, h: usize, rgb: &[u8], bgra: &[u8]) -> f64 {
        let mut mse = 0.0f64;
        for i in 0..(w * h) {
            let dr = f64::from(rgb[i * 3]) - f64::from(bgra[i * 4 + 2]);
            let dg = f64::from(rgb[i * 3 + 1]) - f64::from(bgra[i * 4 + 1]);
            let db = f64::from(rgb[i * 3 + 2]) - f64::from(bgra[i * 4]);
            mse += dr * dr + dg * dg + db * db;
        }
        mse /= (w * h * 3) as f64;
        if mse == 0.0 {
            return 99.0;
        }
        10.0 * ((255.0f64 * 255.0) / mse).log10()
    }

    #[test]
    fn encodes_valid_jpeg_markers_and_handles_odd_dimensions() {
        let rgb = synthetic_gradient_rgb(101, 55);
        let jpg = encode_rgb_to_jpeg(101, 55, &rgb, 65);
        assert!(jpg.len() > 200);
        assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);
        assert!(jpg.len() < rgb.len());
    }

    #[test]
    fn quality_controls_output_size_and_compresses_320x180() {
        let rgb = synthetic_gradient_rgb(320, 180);
        let low = encode_rgb_to_jpeg(320, 180, &rgb, 30);
        let high = encode_rgb_to_jpeg(320, 180, &rgb, 85);
        assert_eq!(&low[..2], &[0xFF, 0xD8]);
        assert_eq!(&high[high.len() - 2..], &[0xFF, 0xD9]);
        assert!(
            low.len() < high.len(),
            "q30={} should be < q85={}",
            low.len(),
            high.len()
        );
        assert!(low.len() < rgb.len() / 5);
    }

    #[test]
    fn encodes_max_contrast_checkerboard_at_quality_100() {
        let (w, h) = (64usize, 64usize);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let v = if ((x / 4) + (y / 4)) % 2 == 0 {
                    255u8
                } else {
                    0u8
                };
                rgb.extend_from_slice(&[v, v, v]);
            }
        }
        let jpg = encode_rgb_to_jpeg(w as u16, h as u16, &rgb, 100);
        assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);
        let decoded = decode_jpeg_to_bgra(&jpg).expect("decode checkerboard");
        assert_eq!((decoded.width, decoded.height), (64, 64));
        assert!(psnr_rgb_vs_bgra(w, h, &rgb, &decoded.bgra) > 35.0);
    }

    #[test]
    fn aan_fdct_matches_reference_dct() {
        let mut input = [0.0f32; 64];
        for i in 0..64 {
            input[i] = ((i * 37) % 256) as f32 - 128.0;
        }
        let basis = build_dct_basis();
        let mut tmp = [0.0f32; 64];
        for y in 0..8 {
            for u in 0..8 {
                let mut sum = 0.0f32;
                for x in 0..8 {
                    sum += input[y * 8 + x] * basis[u][x];
                }
                tmp[y * 8 + u] = sum;
            }
        }
        let mut reference = [0.0f32; 64];
        for u in 0..8 {
            for v in 0..8 {
                let mut sum = 0.0f32;
                for y in 0..8 {
                    sum += tmp[y * 8 + u] * basis[v][y];
                }
                reference[v * 8 + u] = sum;
            }
        }

        let mut aan = input;
        aan_fdct_2d(&mut aan);
        let mut max_err = 0.0f32;
        for v in 0..8 {
            for u in 0..8 {
                let got = aan[v * 8 + u] / (8.0 * AAN_SCALE[u] * AAN_SCALE[v]);
                let err = (got - reference[v * 8 + u]).abs();
                if err > max_err {
                    max_err = err;
                }
            }
        }
        assert!(max_err < 1e-3, "AAN DCT max error too large: {max_err}");
    }

    #[test]
    fn encode_bgra_and_rgb_roundtrip_decode_high_psnr() {
        for &(w, h) in &[(101usize, 55usize), (320usize, 180usize)] {
            let bgra = synthetic_gradient_with_solid_block_bgra(w, h);
            let mut rgb = Vec::with_capacity(w * h * 3);
            for px in bgra.chunks_exact(4) {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            }

            let jpg_rgb = encode_rgb_to_jpeg(w as u16, h as u16, &rgb, 80);
            let mut jpg_bgra = Vec::new();
            encode_bgra_to_jpeg_into(w as u16, h as u16, &bgra, 80, &mut jpg_bgra);
            assert_eq!(
                jpg_rgb, jpg_bgra,
                "RGB and BGRA encoders must match byte-for-byte"
            );

            let decoded = decode_jpeg_to_bgra(&jpg_bgra).expect("decode 4:2:0 JPEG");
            assert_eq!((decoded.width as usize, decoded.height as usize), (w, h));
            let psnr = psnr_rgb_vs_bgra(w, h, &rgb, &decoded.bgra);
            assert!(psnr > 30.0, "PSNR for {w}x{h} at Q80 too low: {psnr:.2} dB");

            // Check interior of the solid teal block (away from block edges)
            let sample_x = (w / 6).max(8);
            let sample_y = (h / 6).max(8);
            let off = (sample_y * w + sample_x) * 4;
            let (b, g, r) = (
                decoded.bgra[off] as i32,
                decoded.bgra[off + 1] as i32,
                decoded.bgra[off + 2] as i32,
            );
            assert!(
                (r - 32).abs() <= 4 && (g - 159).abs() <= 4 && (b - 189).abs() <= 4,
                "solid patch drifted too far for {w}x{h}: got RGB=({r},{g},{b})"
            );
            assert_eq!(decoded.bgra[off + 3], 255);
        }
    }

    #[test]
    fn decode_rejects_malformed_truncated_and_oversized_inputs() {
        assert!(decode_jpeg_to_bgra(&[]).is_err());
        assert!(decode_jpeg_to_bgra(&[0xFF, 0xD8, 0xFF, 0xD9]).is_err());
        assert!(decode_jpeg_to_bgra(b"not a jpeg at all").is_err());

        // Truncated real JPEG
        let rgb = synthetic_gradient_rgb(64, 64);
        let valid = encode_rgb_to_jpeg(64, 64, &rgb, 75);
        assert!(decode_jpeg_to_bgra(&valid[..valid.len() / 2]).is_err());
        assert!(decode_jpeg_to_bgra(&valid[..40]).is_err());

        // Oversized SOF0 header (> 4096)
        let mut oversized = vec![
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 17, 8, 0x20, 0x00, // height = 8192
            0x20, 0x00, // width = 8192
            3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9,
        ];
        assert!(decode_jpeg_to_bgra(&oversized).is_err());
        oversized[7] = 0x00;
        oversized[8] = 0x00; // height = 0
        assert!(decode_jpeg_to_bgra(&oversized).is_err());
    }
}
