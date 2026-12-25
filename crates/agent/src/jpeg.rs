//! Pure-Rust, zero-dependency Baseline DCT JPEG encoder (ITU-T T.81, YCbCr 4:4:4).
//! Used for efficient 30–50 workstation thumbnail streaming (~320x180) and on-demand HD (~1280x720).

use std::f32::consts::PI;
use std::sync::OnceLock;

/// Maps zigzag index `k` (0..64) -> natural 8x8 index `row * 8 + col`.
const ZIGZAG_TO_NATURAL: [usize; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10,
    17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

/// Standard ITU-T T.81 Annex K.1 luminance quantization table (natural order).
const STD_QUANT_LUMA: [u8; 64] = [
    16, 11, 10, 16,  24,  40,  51,  61,
    12, 12, 14, 19,  26,  58,  60,  55,
    14, 13, 16, 24,  40,  57,  69,  56,
    14, 17, 22, 29,  51,  87,  80,  62,
    18, 22, 37, 56,  68, 109, 103,  77,
    24, 35, 55, 64,  81, 104, 113,  92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103,  99,
];

/// Standard ITU-T T.81 Annex K.1 chrominance quantization table (natural order).
const STD_QUANT_CHROMA: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

// Standard ITU-T T.81 Annex K.3 Huffman tables (counts for bit lengths 1..=16).
const STD_DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const STD_DC_LUMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const STD_DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const STD_DC_CHROMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const STD_AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const STD_AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12,
    0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08,
    0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16,
    0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79,
    0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98,
    0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
    0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4,
    0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea,
    0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const STD_AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const STD_AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21,
    0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91,
    0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34,
    0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38,
    0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
    0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78,
    0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96,
    0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
    0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2,
    0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9,
    0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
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
        let cu = if u == 0 {
            1.0 / 2.0f32.sqrt()
        } else {
            1.0
        };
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

struct BitWriter {
    buf: Vec<u8>,
    bit_buf: u64,
    bit_count: u8,
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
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

fn fdct_and_quantize(
    block: &[f32; 64],
    basis: &[[f32; 8]; 8],
    quant_zz: &[f32; 64],
    out_zz: &mut [i32; 64],
) {
    let mut tmp = [0.0f32; 64];
    // 1D DCT on rows
    for y in 0..8 {
        let row = y * 8;
        for u in 0..8 {
            let bu = &basis[u];
            let mut sum = 0.0f32;
            for x in 0..8 {
                sum += block[row + x] * bu[x];
            }
            tmp[row + u] = sum;
        }
    }
    // 1D DCT on columns into natural array
    let mut dct = [0.0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let bv = &basis[v];
            let mut sum = 0.0f32;
            for y in 0..8 {
                sum += tmp[y * 8 + u] * bv[y];
            }
            dct[v * 8 + u] = sum;
        }
    }
    // Zigzag & quantize (clamped to [-1023, 1023] so DC diff fits cat<=11 and AC fits cat<=10)
    for k in 0..64 {
        let q = dct[ZIGZAG_TO_NATURAL[k]] * quant_zz[k];
        out_zz[k] = (q.round() as i32).clamp(-1023, 1023);
    }
}

fn encode_block(
    bw: &mut BitWriter,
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

/// Encode a tightly-packed 24-bit RGB buffer (`width * height * 3` bytes, top-down)
/// into a valid Baseline DCT JFIF JPEG (YCbCr 4:4:4).
pub fn encode_rgb_to_jpeg(width: u16, height: u16, rgb: &[u8], quality: u8) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return Vec::new();
    }

    let tbl = tables();
    let q_luma_zz = scale_quant_table_zigzag(&STD_QUANT_LUMA, quality);
    let q_chroma_zz = scale_quant_table_zigzag(&STD_QUANT_CHROMA, quality);

    let mut inv_q_luma = [0.0f32; 64];
    let mut inv_q_chroma = [0.0f32; 64];
    for k in 0..64 {
        inv_q_luma[k] = 1.0 / (q_luma_zz[k] as f32);
        inv_q_chroma[k] = 1.0 / (q_chroma_zz[k] as f32);
    }

    let mut bw = BitWriter::with_capacity((w * h / 2).max(1024));
    // SOI
    bw.buf.extend_from_slice(&[0xFF, 0xD8]);
    // APP0 (JFIF 1.01)
    bw.buf.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10,
        b'J', b'F', b'I', b'F', 0x00,
        0x01, 0x01,
        0x00, // aspect ratio units = none
        0x00, 0x01, 0x00, 0x01,
        0x00, 0x00,
    ]);
    // DQT (Y = 0, C = 1)
    write_dqt(&mut bw.buf, 0, &q_luma_zz);
    write_dqt(&mut bw.buf, 1, &q_chroma_zz);
    // SOF0 (Baseline DCT, 8-bit, 3 components, 4:4:4 sampling)
    bw.buf.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    bw.buf.extend_from_slice(&height.to_be_bytes());
    bw.buf.extend_from_slice(&width.to_be_bytes());
    bw.buf.extend_from_slice(&[
        3,
        1, 0x11, 0, // Y: 1x1, quant table 0
        2, 0x11, 1, // Cb: 1x1, quant table 1
        3, 0x11, 1, // Cr: 1x1, quant table 1
    ]);
    // DHT
    write_dht(&mut bw.buf, 0x00, &STD_DC_LUMA_BITS, &STD_DC_LUMA_VALS);
    write_dht(&mut bw.buf, 0x10, &STD_AC_LUMA_BITS, &STD_AC_LUMA_VALS);
    write_dht(&mut bw.buf, 0x01, &STD_DC_CHROMA_BITS, &STD_DC_CHROMA_VALS);
    write_dht(&mut bw.buf, 0x11, &STD_AC_CHROMA_BITS, &STD_AC_CHROMA_VALS);
    // SOS
    bw.buf.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 12,
        3,
        1, 0x00, // Y: DC 0, AC 0
        2, 0x11, // Cb: DC 1, AC 1
        3, 0x11, // Cr: DC 1, AC 1
        0x00, 0x3F, 0x00,
    ]);

    let mut y_block = [0.0f32; 64];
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
            for dy in 0..8 {
                let py = (by + dy).min(h - 1);
                let row_off = py * w * 3;
                for dx in 0..8 {
                    let px = (bx + dx).min(w - 1);
                    let off = row_off + px * 3;
                    let r = rgb[off] as f32;
                    let g = rgb[off + 1] as f32;
                    let b = rgb[off + 2] as f32;

                    let idx = dy * 8 + dx;
                    y_block[idx] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    cb_block[idx] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                    cr_block[idx] = 0.5 * r - 0.418688 * g - 0.081312 * b;
                }
            }

            fdct_and_quantize(&y_block, &tbl.dct_basis, &inv_q_luma, &mut zz);
            encode_block(&mut bw, &zz, &mut prev_dc_y, &tbl.dc_luma, &tbl.ac_luma);

            fdct_and_quantize(&cb_block, &tbl.dct_basis, &inv_q_chroma, &mut zz);
            encode_block(&mut bw, &zz, &mut prev_dc_cb, &tbl.dc_chroma, &tbl.ac_chroma);

            fdct_and_quantize(&cr_block, &tbl.dct_basis, &inv_q_chroma, &mut zz);
            encode_block(&mut bw, &zz, &mut prev_dc_cr, &tbl.dc_chroma, &tbl.ac_chroma);

            bx += 8;
        }
        by += 8;
    }

    bw.flush_pad_ones();
    // EOI
    bw.buf.extend_from_slice(&[0xFF, 0xD9]);
    bw.buf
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
        assert!(low.len() < high.len(), "q30={} should be < q85={}", low.len(), high.len());
        assert!(low.len() < rgb.len() / 5);
    }

    #[test]
    fn encodes_max_contrast_checkerboard_at_quality_100() {
        let (w, h) = (64usize, 64usize);
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let v = if ((x / 4) + (y / 4)) % 2 == 0 { 255u8 } else { 0u8 };
                rgb.extend_from_slice(&[v, v, v]);
            }
        }
        let jpg = encode_rgb_to_jpeg(w as u16, h as u16, &rgb, 100);
        assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9]);
    }
}
