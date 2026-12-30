//! Re-exports the shared zero-dependency Baseline DCT JPEG encoder (YCbCr 4:2:0, AAN Fast DCT)
//! from `qlpm-common`.

pub use qlpm_common::jpeg::{
    encode_bgra_to_jpeg_into, encode_rgb_to_jpeg, encode_rgb_to_jpeg_into,
};
