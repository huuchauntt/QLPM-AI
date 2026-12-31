//! Manifest cập nhật máy học sinh: phiên bản, dung lượng, SHA-256, tên
//! file và chữ ký Ed25519 của máy giáo viên.
//!
//! Vì sao không ký bằng khóa phòng (HMAC) như bản v1.3.0 đầu tiên: agent
//! chạy bằng tài khoản học sinh phải đọc được khóa phòng trong
//! `agent_secret.conf`, và thư mục `logs/update` học sinh ghi được. Nếu
//! chữ ký gói chỉ là HMAC khóa phòng, học sinh tự ký được `MayTram.exe`
//! giả rồi bộ cập nhật quyền SYSTEM cài nó — leo quyền SYSTEM. Nay máy
//! giáo viên giữ khóa riêng Ed25519 (chỉ ở `server_data` phía giáo
//! viên, không gửi mạng, không ghi nhật ký); máy học sinh chỉ ghim khóa
//! công khai trong `update_public_key.conf` ở thư mục cài đặt (ACL:
//! SYSTEM/Administrators toàn quyền, Users chỉ đọc — bộ cài quyền quản
//! trị ghi lúc cài/ghép nối). Biết khóa phòng hay ghi được `logs/update`
//! không còn đủ để giả gói cập nhật.
//!
//! Đây vẫn không phải chữ ký số Windows của nhà phát hành: nó chứng
//! minh gói do đúng máy giáo viên đã ghim khóa phát hành, trong mô hình
//! phòng học LAN.

use crate::crypto::{hex_decode, hex_encode, random_bytes, sha256};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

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

/// Tên file duy nhất được phép trong manifest cập nhật. Chữ ký gắn với
/// tên này nên gói ký cho file khác không dùng lại được cho MayTram.
pub const UPDATE_PACKAGE_FILE_NAME: &str = "MayTram.exe";
/// File ghim khóa công khai cập nhật ở thư mục cài đặt máy học sinh
/// (cạnh `agent_secret.conf`, cùng ACL Users chỉ đọc).
pub const UPDATE_PUBLIC_KEY_FILE_NAME: &str = "update_public_key.conf";
/// Khóa trong `update_public_key.conf` (và trong dữ liệu ghép nối niêm
/// phong máy giáo viên gửi cho bộ cài).
pub const UPDATE_PUBLIC_KEY_FIELD: &str = "update_public_key";
/// Khóa công khai Ed25519: 32 byte = 64 ký tự hex.
pub const UPDATE_PUBLIC_KEY_HEX_LEN: usize = 64;
/// Chữ ký Ed25519: 64 byte = 128 ký tự hex (dài gấp đôi HMAC cũ; giới
/// hạn độ dài chuỗi trong wire `UpdateBegin.signature` đã nâng theo).
pub const UPDATE_SIGNATURE_HEX_LEN: usize = 128;

/// Thông điệp dùng chung khi máy chưa ghim khóa công khai: từ chối cập
/// nhật tự động và chỉ rõ cách khắc phục duy nhất (cài thủ công bằng bộ
/// cài quyền quản trị để ghim khóa), không tự nhận khóa qua mạng từ
/// agent tài khoản học sinh — kẻ biết khóa phòng giả máy giáo viên sẽ
/// ghim được khóa của kẻ đó.
pub const UPDATE_NO_PINNED_KEY_MESSAGE: &str = "Máy chưa ghim khóa công khai cập nhật của máy giáo viên nên từ chối cập nhật tự động. Thầy cài thủ công một lần cuối bằng bộ cài QLPM-AI (quyền quản trị, chọn đúng phòng/mã phòng khi máy giáo viên đang mở) để ghim khóa, rồi các bản sau mới tự cập nhật được.";

pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').split('.');
    let a: u64 = it.next()?.parse().ok()?;
    let b: u64 = it.next().unwrap_or("0").parse().ok()?;
    let c: u64 = it.next().unwrap_or("0").parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

pub fn version_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Dấu phiên bản nhúng trong `MayTram.exe` để máy giáo viên nhận diện
/// đúng bản của file thầy chọn ở thư mục bất kỳ, kể cả khi file đã đổi
/// tên. Agent ghi dấu này vào `health.txt` sau xác thực nên chuỗi luôn
/// có mặt trong chương trình thật; gói cũ chưa có dấu chỉ nhận diện
/// được qua phiên bản ghi trong tên file ZIP/file chọn.
pub const MAYTRAM_VERSION_MARKER_PREFIX: &str = "QLPM-AI-MAYTRAM-VERSION=";

pub fn maytram_version_marker(version: &str) -> String {
    format!("{MAYTRAM_VERSION_MARKER_PREFIX}{version}")
}

fn version_at(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let candidate = text[start..i].trim_end_matches('.');
            if candidate.matches('.').count() == 2 && parse_version(candidate).is_some() {
                return Some(candidate.to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Nhận diện phiên bản gói học sinh: ưu tiên dấu nhúng trong file,
/// sau đó phiên bản trong tên nguồn (ví dụ gói tải
/// `QLPM-AI-v1.12.0-windows-x64.zip`). Không đoán khi không có dấu.
pub fn detect_package_version(data: &[u8], source_name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(data);
    if let Some(at) = text.find(MAYTRAM_VERSION_MARKER_PREFIX) {
        if let Some(version) = version_at(&text[at + MAYTRAM_VERSION_MARKER_PREFIX.len()..]) {
            return Some(version);
        }
    }
    version_at(source_name)
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex_encode(&sha256(data))
}

fn manifest_msg(version: &str, size: u64, sha_hex: &str) -> Vec<u8> {
    // v2: Ed25519. Bản v1 (HMAC khóa phòng) không còn được chấp nhận ở
    // bất cứ phía nào; đổi cả nhãn miền để chữ ký cũ không dùng lại được.
    format!(
        "QLPM-AI-UPDATE-v2\n{version}\n{size}\n{}\n{UPDATE_PACKAGE_FILE_NAME}",
        sha_hex.to_ascii_lowercase()
    )
    .into_bytes()
}

/// Cặp khóa ký cập nhật của máy giáo viên. Khóa riêng (seed 32 byte)
/// chỉ tồn tại phía giáo viên; `seed_hex` chỉ dùng để lưu/đọc file
/// riêng trong `server_data`, tuyệt đối không ghi nhật ký/gửi mạng.
#[derive(Clone)]
pub struct UpdateSigningKey {
    signing: SigningKey,
}

/// Debug chỉ hiện dấu vân tay khóa công khai, không bao giờ lộ khóa riêng.
impl std::fmt::Debug for UpdateSigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "UpdateSigningKey(public_fingerprint={})",
            self.public_key_fingerprint()
        )
    }
}

impl UpdateSigningKey {
    /// Sinh cặp khóa mới từ CSPRNG của hệ điều hành (cùng nguồn ngẫu
    /// nhiên fail-closed với các bí mật khác của QLPM-AI).
    pub fn generate() -> Self {
        let seed = random_bytes(32);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&seed);
        Self {
            signing: SigningKey::from_bytes(&bytes),
        }
    }

    /// Đọc lại khóa riêng đã lưu (hex 64 ký tự). Sai định dạng thì lỗi
    /// rõ ràng — không tự sinh khóa mới lặng lẽ vì khóa mới làm mọi máy
    /// đã ghim khóa cũ từ chối cập nhật mà không ai hiểu vì sao.
    pub fn from_seed_hex(seed_hex: &str) -> Result<Self, String> {
        let raw = hex_decode(seed_hex.trim())
            .filter(|b| b.len() == 32)
            .ok_or_else(|| {
                "Khóa riêng ký cập nhật của máy giáo viên không hợp lệ (cần đúng 64 ký tự hex)."
                    .to_string()
            })?;
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&raw);
        Ok(Self {
            signing: SigningKey::from_bytes(&bytes),
        })
    }

    /// Seed hex để lưu file riêng phía giáo viên. Không bao giờ đưa
    /// giá trị này vào nhật ký, giao diện hay gói tin mạng.
    pub fn seed_hex(&self) -> String {
        hex_encode(&self.signing.to_bytes())
    }

    /// Khóa công khai hex gửi cho bộ cài máy học sinh qua ghép nối để
    /// ghim. Khóa này công khai được, không phải bí mật.
    pub fn public_key_hex(&self) -> String {
        hex_encode(self.signing.verifying_key().as_bytes())
    }

    /// Dấu vân tay ngắn của khóa công khai (8 ký tự đầu SHA-256) để
    /// thầy đối chiếu máy giáo viên/máy học sinh đang ghim cùng khóa mà
    /// không phải chép chuỗi 64 ký tự.
    pub fn public_key_fingerprint(&self) -> String {
        public_key_fingerprint(&self.public_key_hex())
    }

    /// Ký manifest (phiên bản + dung lượng + SHA-256 + tên file).
    /// Trả chữ ký hex 128 ký tự đi trong `UpdateBegin.signature` và
    /// `ready.conf` như trước, chỉ dài hơn HMAC cũ.
    pub fn sign_manifest(&self, version: &str, size: u64, sha_hex: &str) -> String {
        let signature = self.signing.sign(&manifest_msg(version, size, sha_hex));
        hex_encode(&signature.to_bytes())
    }
}

/// Dấu vân tay ngắn của một khóa công khai hex bất kỳ (xem
/// `UpdateSigningKey::public_key_fingerprint`).
pub fn public_key_fingerprint(public_key_hex: &str) -> String {
    let digest = sha256(public_key_hex.trim().to_ascii_lowercase().as_bytes());
    hex_encode(&digest[..4])
}

/// Phân tích khóa công khai đã ghim. `None` khi thiếu/sai định dạng —
/// phía gọi phải từ chối cập nhật (fail-closed), không bỏ qua kiểm tra.
pub fn parse_update_public_key(public_key_hex: &str) -> Option<VerifyingKey> {
    let raw = hex_decode(public_key_hex.trim()).filter(|b| b.len() == 32)?;
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&raw);
    VerifyingKey::from_bytes(&bytes).ok()
}

pub fn is_valid_update_public_key_hex(public_key_hex: &str) -> bool {
    public_key_hex.trim().len() == UPDATE_PUBLIC_KEY_HEX_LEN
        && parse_update_public_key(public_key_hex).is_some()
}

/// Kiểm tra chữ ký manifest bằng khóa công khai đã ghim trên máy học
/// sinh. `pinned_public_key_hex` là `None`/rỗng khi máy chưa ghim khóa
/// (cài từ bản cũ hoặc cài thủ công khi chưa liên lạc được máy giáo
/// viên): từ chối kèm hướng dẫn cài thủ công lần cuối. Chữ ký HMAC
/// khóa phòng kiểu cũ (64 ký tự hex) bị từ chối tại đây vì sai độ dài
/// và không phải chữ ký Ed25519 của khóa đã ghim.
pub fn verify_manifest(
    pinned_public_key_hex: Option<&str>,
    version: &str,
    size: u64,
    sha_hex: &str,
    signature_hex: &str,
) -> Result<(), String> {
    let pinned = pinned_public_key_hex
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| UPDATE_NO_PINNED_KEY_MESSAGE.to_string())?;
    let verifying_key = parse_update_public_key(pinned).ok_or_else(|| {
        "Khóa công khai cập nhật đã ghim trên máy này không hợp lệ nên từ chối cập nhật tự động. Thầy cài lại thủ công bằng bộ cài QLPM-AI (quyền quản trị) để ghim lại khóa.".to_string()
    })?;
    if parse_version(version).is_none() || size == 0 || size > MAX_UPDATE_BYTES {
        return Err(format!(
            "Manifest cập nhật không hợp lệ (phiên bản {version}, dung lượng {size} byte)."
        ));
    }
    if sha_hex.len() != 64 || !sha_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Manifest cập nhật thiếu mã kiểm tra SHA-256 hợp lệ.".into());
    }
    let signature_raw = hex_decode(signature_hex.trim())
        .filter(|b| b.len() == 64)
        .ok_or_else(|| {
            "Chữ ký gói cập nhật không phải chữ ký Ed25519 hợp lệ (cần 128 ký tự hex); chữ ký khóa phòng kiểu cũ không còn được chấp nhận.".to_string()
        })?;
    let mut signature_bytes = [0u8; 64];
    signature_bytes.copy_from_slice(&signature_raw);
    let signature = Signature::from_bytes(&signature_bytes);
    verifying_key
        .verify(&manifest_msg(version, size, sha_hex), &signature)
        .map_err(|_| {
            "Chữ ký gói cập nhật không khớp khóa công khai đã ghim của máy giáo viên; từ chối gói."
                .to_string()
        })
}

/// Kiểm tra cấu trúc PE tối thiểu của chương trình Windows, chặt hơn
/// dấu `MZ`: header DOS + `e_lfanew` trong giới hạn, chữ ký `PE\0\0`,
/// COFF header (máy x86/x64/ARM64, số section hợp lý, cờ executable,
/// không phải DLL), optional header đúng magic PE32/PE32+ có điểm vào
/// chương trình, bảng section nằm trọn trong file và dữ liệu thô của
/// từng section không vượt cuối file. Mọi phép cộng đều kiểm tra tràn.
/// Gói ký đúng nhưng không phải PE thật vẫn bị từ chối trước khi bộ cập
/// nhật SYSTEM thay `MayTram.exe`.
pub fn validate_pe_executable(data: &[u8]) -> Result<(), String> {
    let invalid = |why: &str| -> String {
        format!("Gói cập nhật không phải chương trình Windows hợp lệ ({why})")
    };
    if data.len() < 64 || &data[..2] != b"MZ" {
        return Err(invalid("thiếu dấu MZ/header DOS"));
    }
    let read_u16 = |offset: usize| -> Option<u16> {
        data.get(offset..offset.checked_add(2)?)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        data.get(offset..offset.checked_add(4)?)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    // e_lfanew: vị trí PE header, phải sau header DOS và còn đủ chỗ cho
    // chữ ký PE + COFF header (24 byte).
    let pe_offset = read_u32(0x3c).ok_or_else(|| invalid("không đọc được e_lfanew"))? as usize;
    if pe_offset < 64 {
        return Err(invalid("e_lfanew chồng header DOS"));
    }
    let coff_offset = pe_offset
        .checked_add(4)
        .ok_or_else(|| invalid("e_lfanew tràn"))?;
    if data.get(pe_offset..coff_offset) != Some(b"PE\0\0".as_slice()) {
        return Err(invalid("thiếu chữ ký PE"));
    }
    let machine = read_u16(coff_offset).ok_or_else(|| invalid("thiếu COFF header"))?;
    if !matches!(machine, 0x8664 | 0x014c | 0xaa64) {
        return Err(invalid("kiến trúc máy trong COFF header không hỗ trợ"));
    }
    let section_count = read_u16(coff_offset + 2).ok_or_else(|| invalid("thiếu số section"))?;
    if section_count == 0 || section_count > 96 {
        return Err(invalid("số section không hợp lý"));
    }
    let optional_size = read_u16(coff_offset + 16)
        .ok_or_else(|| invalid("thiếu kích thước optional header"))?
        as usize;
    let characteristics = read_u16(coff_offset + 18).ok_or_else(|| invalid("thiếu cờ COFF"))?;
    // IMAGE_FILE_EXECUTABLE_IMAGE phải bật, IMAGE_FILE_DLL phải tắt:
    // MayTram.exe là chương trình chạy được, không phải thư viện/object.
    if characteristics & 0x0002 == 0 || characteristics & 0x2000 != 0 {
        return Err(invalid("không phải file chương trình thực thi"));
    }
    let optional_offset = coff_offset
        .checked_add(20)
        .ok_or_else(|| invalid("COFF header tràn"))?;
    if optional_size < 32 {
        return Err(invalid("optional header quá nhỏ"));
    }
    let optional_end = optional_offset
        .checked_add(optional_size)
        .ok_or_else(|| invalid("optional header tràn"))?;
    if optional_end > data.len() {
        return Err(invalid("optional header vượt cuối file"));
    }
    let magic = read_u16(optional_offset).ok_or_else(|| invalid("thiếu magic optional header"))?;
    if !matches!(magic, 0x10b | 0x20b) {
        return Err(invalid("magic optional header không phải PE32/PE32+"));
    }
    // AddressOfEntryPoint nằm ở offset 16 trong optional header cả hai
    // dạng PE32/PE32+; chương trình thật luôn có điểm vào khác 0.
    let entry_point =
        read_u32(optional_offset + 16).ok_or_else(|| invalid("thiếu điểm vào chương trình"))?;
    if entry_point == 0 {
        return Err(invalid("điểm vào chương trình bằng 0"));
    }
    let section_table_end = optional_end
        .checked_add(section_count as usize * 40)
        .ok_or_else(|| invalid("bảng section tràn"))?;
    if section_table_end > data.len() {
        return Err(invalid("bảng section vượt cuối file"));
    }
    for index in 0..section_count as usize {
        let section = optional_end + index * 40;
        let raw_size =
            read_u32(section + 16).ok_or_else(|| invalid("section thiếu dung lượng"))? as u64;
        let raw_offset =
            read_u32(section + 20).ok_or_else(|| invalid("section thiếu vị trí dữ liệu"))? as u64;
        if raw_size > 0 {
            let raw_end = raw_offset
                .checked_add(raw_size)
                .ok_or_else(|| invalid("dữ liệu section tràn"))?;
            if raw_offset == 0 || raw_end > data.len() as u64 {
                return Err(invalid("dữ liệu section vượt cuối file"));
            }
        }
    }
    Ok(())
}

/// Kiểm tra trọn gói trước khi đặt vào hàng chờ (agent) hoặc áp dụng
/// (bộ cập nhật SYSTEM): cấu trúc PE, chữ ký Ed25519 bằng khóa đã ghim
/// trên đúng phiên bản/dung lượng/SHA-256/tên file, và SHA-256 của dữ
/// liệu thật khớp manifest. Sửa 1 byte, đổi phiên bản hay ký bằng khóa
/// khác đều bị từ chối tại đây.
pub fn verify_package(
    pinned_public_key_hex: Option<&str>,
    version: &str,
    data: &[u8],
    sha_hex: &str,
    signature_hex: &str,
) -> Result<(), String> {
    if data.len() as u64 > MAX_UPDATE_BYTES {
        return Err("Gói cập nhật vượt dung lượng tối đa cho phép.".into());
    }
    validate_pe_executable(data)?;
    verify_manifest(
        pinned_public_key_hex,
        version,
        data.len() as u64,
        sha_hex,
        signature_hex,
    )?;
    if sha256_hex(data) != sha_hex.to_ascii_lowercase() {
        return Err("Mã kiểm tra SHA-256 của gói cập nhật không khớp.".into());
    }
    Ok(())
}

/// PE tối thiểu hợp lệ để các crate khác dùng trong kiểm thử (gói giả
/// `MZ...` không còn qua được `validate_pe_executable`). Chỉ là dữ liệu
/// thử cấu trúc, không chạy được như chương trình thật.
#[doc(hidden)]
pub fn minimal_pe_fixture(payload: &[u8]) -> Vec<u8> {
    let pe_offset = 64usize;
    let optional_size = 240usize; // PE32+ đầy đủ như bản build x64 thật
    let section_table = pe_offset + 4 + 20 + optional_size;
    let raw_offset = section_table + 40;
    let mut data = vec![0u8; raw_offset];
    data[0] = b'M';
    data[1] = b'Z';
    data[0x3c..0x40].copy_from_slice(&(pe_offset as u32).to_le_bytes());
    data[pe_offset..pe_offset + 4].copy_from_slice(b"PE\0\0");
    let coff = pe_offset + 4;
    data[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes()); // x64
    data[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // 1 section
    data[coff + 16..coff + 18].copy_from_slice(&(optional_size as u16).to_le_bytes());
    data[coff + 18..coff + 20].copy_from_slice(&0x0022u16.to_le_bytes()); // executable
    let optional = coff + 20;
    data[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
    data[optional + 16..optional + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // entry RVA
    data[section_table..section_table + 5].copy_from_slice(b".text");
    data[section_table + 16..section_table + 20]
        .copy_from_slice(&(payload.len() as u32).to_le_bytes());
    data[section_table + 20..section_table + 24]
        .copy_from_slice(&(raw_offset as u32).to_le_bytes());
    data.extend_from_slice(payload);
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::hmac_sha256;

    #[test]
    fn version_compare_and_antidowngrade() {
        assert!(version_newer("1.3.0", "1.2.9"));
        assert!(!version_newer("1.2.0", "1.2.0"));
        assert!(!version_newer("1.1.9", "1.2.0"));
        assert!(!version_newer("abc", "1.2.0"));
    }

    #[test]
    #[cfg_attr(windows, ignore)]
    fn package_version_detected_from_marker_then_source_name() {
        let marker = maytram_version_marker("1.12.0");
        let data = minimal_pe_fixture(marker.as_bytes());
        assert_eq!(
            detect_package_version(&data, "MayTram.exe").as_deref(),
            Some("1.12.0")
        );
        assert_eq!(
            detect_package_version(b"old", "QLPM-AI-v1.11.0-windows-x64.zip").as_deref(),
            Some("1.11.0")
        );
        assert_eq!(detect_package_version(b"old", "MayTram.exe"), None);
    }

    #[test]
    fn ed25519_manifest_sign_verify_tamper_and_wrong_key() {
        let teacher = UpdateSigningKey::generate();
        let pinned = teacher.public_key_hex();
        assert_eq!(pinned.len(), UPDATE_PUBLIC_KEY_HEX_LEN);
        let data = minimal_pe_fixture(b"new agent bytes");
        let sha = sha256_hex(&data);
        let sig = teacher.sign_manifest("1.3.1", data.len() as u64, &sha);
        assert_eq!(sig.len(), UPDATE_SIGNATURE_HEX_LEN);
        assert!(verify_package(Some(&pinned), "1.3.1", &data, &sha, &sig).is_ok());
        assert!(verify_manifest(Some(&pinned), "1.3.1", data.len() as u64, &sha, &sig).is_ok());

        // Sửa 1 byte: SHA-256 không còn khớp.
        let mut tampered = data.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(verify_package(Some(&pinned), "1.3.1", &tampered, &sha, &sig).is_err());
        // Đổi phiên bản/dung lượng trong manifest: chữ ký không khớp.
        assert!(verify_package(Some(&pinned), "1.3.2", &data, &sha, &sig).is_err());
        assert!(
            verify_manifest(Some(&pinned), "1.3.1", data.len() as u64 + 1, &sha, &sig).is_err()
        );

        // Khóa khác ký (học sinh tự sinh cặp khóa): bị từ chối.
        let attacker = UpdateSigningKey::generate();
        let forged = attacker.sign_manifest("1.3.1", data.len() as u64, &sha);
        let err = verify_package(Some(&pinned), "1.3.1", &data, &sha, &forged).unwrap_err();
        assert!(err.contains("không khớp khóa công khai đã ghim"), "{err}");

        // Chữ ký HMAC khóa phòng kiểu cũ (học sinh đọc được khóa phòng
        // trong agent_secret.conf) không còn được chấp nhận, kể cả khi
        // HMAC tính đúng theo công thức v1 lẫn khi đệm cho đủ 128 hex.
        let room_key = "room-key-12345678901234567890";
        let legacy_msg = format!(
            "QLPM-AI-UPDATE-v1\n1.3.1\n{}\n{sha}\nMayTram.exe",
            data.len()
        );
        let legacy_sig = hex_encode(&hmac_sha256(room_key.as_bytes(), legacy_msg.as_bytes()));
        assert!(verify_package(Some(&pinned), "1.3.1", &data, &sha, &legacy_sig).is_err());
        let padded = format!("{legacy_sig}{legacy_sig}");
        assert!(verify_package(Some(&pinned), "1.3.1", &data, &sha, &padded).is_err());
    }

    #[test]
    fn missing_or_invalid_pinned_key_refuses_update() {
        let teacher = UpdateSigningKey::generate();
        let data = minimal_pe_fixture(b"payload");
        let sha = sha256_hex(&data);
        let sig = teacher.sign_manifest("9.9.9", data.len() as u64, &sha);
        for pinned in [None, Some(""), Some("   ")] {
            let err = verify_package(pinned, "9.9.9", &data, &sha, &sig).unwrap_err();
            assert!(err.contains("cài thủ công một lần cuối"), "{err}");
        }
        let err = verify_package(Some("khong-phai-hex"), "9.9.9", &data, &sha, &sig).unwrap_err();
        assert!(err.contains("ghim lại khóa"), "{err}");
    }

    #[test]
    fn signing_key_seed_roundtrip_keeps_same_public_key() {
        let teacher = UpdateSigningKey::generate();
        let restored = UpdateSigningKey::from_seed_hex(&teacher.seed_hex()).unwrap();
        assert_eq!(restored.public_key_hex(), teacher.public_key_hex());
        assert_eq!(
            restored.public_key_fingerprint(),
            teacher.public_key_fingerprint()
        );
        assert!(UpdateSigningKey::from_seed_hex("abc").is_err());
        assert!(is_valid_update_public_key_hex(&teacher.public_key_hex()));
        assert!(!is_valid_update_public_key_hex("00"));
    }

    #[test]
    fn pe_validation_beyond_mz() {
        let good = minimal_pe_fixture(b"code");
        assert!(validate_pe_executable(&good).is_ok());
        // Chỉ có MZ như gói giả cũ: bị từ chối.
        assert!(validate_pe_executable(b"MZ fake agent bytes").is_err());
        assert!(validate_pe_executable(b"").is_err());
        // e_lfanew trỏ ra ngoài file / tràn.
        let mut bad = good.clone();
        bad[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_pe_executable(&bad).is_err());
        // Mất chữ ký PE.
        let mut bad = good.clone();
        bad[64] = b'X';
        assert!(validate_pe_executable(&bad).is_err());
        // DLL thay vì chương trình.
        let mut bad = good.clone();
        bad[64 + 4 + 18..64 + 4 + 20].copy_from_slice(&0x2002u16.to_le_bytes());
        assert!(validate_pe_executable(&bad).is_err());
        // Section khai dữ liệu vượt cuối file.
        let mut bad = good.clone();
        let section = 64 + 4 + 20 + 240;
        bad[section + 16..section + 20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_pe_executable(&bad).is_err());
        // Cắt cụt file giữa optional header.
        assert!(validate_pe_executable(&good[..100]).is_err());
    }
}
