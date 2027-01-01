use super::*;
use qlpm_common::pairing::{
    generate_pairing_code, PairingClaimVerifier, PAIRING_CODE_TTL_SECS, PAIRING_MAX_ATTEMPTS,
    PAIRING_NO_ACTIVE_CODE, PAIRING_OK, PAIRING_PASSWORD_NOT_SET, PAIRING_WRONG_CODE,
};
use qlpm_common::password::{hash_password, is_current_password_hash, validate_new_password};
use qlpm_common::wire::AGENT_CAP_TEACHER_PASSWORD_HASH;

/// File lưu hash mật khẩu giáo viên trong `server_data`. Chỉ chứa hash
/// PBKDF2 (`qlpm3$...`), không bao giờ chứa mật khẩu gốc: chương trình
/// không lưu mật khẩu gốc ở bất cứ đâu, nên quên mật khẩu thì đặt lại
/// mật khẩu mới tại đây thay vì "xem lại" mật khẩu cũ.
pub(super) const TEACHER_PASSWORD_FILE_NAME: &str = "teacher_password.conf";

/// Mã ghép nối đang hoạt động. Chỉ sống trong bộ nhớ: không ghi đĩa,
/// không ghi nhật ký, mất khi tắt chương trình/chuyển phòng/đặt lại
/// mật khẩu. Dùng một lần duy nhất rồi bị hủy ngay cả khi gửi kết quả
/// thất bại (fail-closed; thầy tạo mã mới).
pub(super) struct ActivePairing {
    code: String,
    expires_at: Instant,
    attempts_left: u8,
    room_generation: u64,
}

pub(super) struct TeacherPasswordState {
    hash: Option<String>,
    pairing: Option<ActivePairing>,
}

impl TeacherPasswordState {
    pub(super) fn load(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join(TEACHER_PASSWORD_FILE_NAME);
        let hash = match fs::read_to_string(&path) {
            Ok(text) => {
                let value = text.lines().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    (key.trim() == "teacher_password_hash").then(|| value.trim().to_string())
                });
                match value {
                    Some(hash) if is_current_password_hash(&hash) => Some(hash),
                    Some(_) => {
                        eprintln!(
                            "[QLPM-AI] File {} chứa hash mật khẩu giáo viên không hợp lệ; coi như chưa đặt mật khẩu, thầy đặt lại trong Cài đặt > Mật khẩu GV & ghép nối.",
                            path.display()
                        );
                        None
                    }
                    None => None,
                }
            }
            Err(_) => None,
        };
        Self {
            hash,
            pairing: None,
        }
    }

    /// Hủy mã ghép nối đang chờ (chuyển phòng/đặt lại mật khẩu).
    pub(super) fn pairing_clear(&mut self) {
        self.pairing = None;
    }

    /// Bỏ mã ghép nối đã hết hạn (gọi trong khóa trạng thái).
    fn expire_pairing(&mut self) {
        if let Some(active) = &self.pairing {
            if Instant::now() >= active.expires_at {
                self.pairing = None;
            }
        }
    }
}

fn save_teacher_password_hash(data_dir: &std::path::Path, hash: &str) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("Không tạo được thư mục dữ liệu máy giáo viên: {e}"))?;
    let path = data_dir.join(TEACHER_PASSWORD_FILE_NAME);
    let tmp = data_dir.join(format!("{TEACHER_PASSWORD_FILE_NAME}.tmp"));
    let body = format!(
        "# QLPM-AI: hash mat khau giao vien (PBKDF2). Khong chua mat khau goc.\n# Dat lai mat khau trong giao dien may giao vien: Cai dat > Mat khau GV & ghep noi.\nteacher_password_hash={hash}\n"
    );
    fs::write(&tmp, body).map_err(|e| format!("Không ghi được hash mật khẩu giáo viên: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Không lưu được hash mật khẩu giáo viên: {e}"))
}

/// Trạng thái hiển thị trong giao diện giáo viên. Không bao giờ chứa
/// hash hay mã ghép nối đang hoạt động (mã chỉ trả về đúng một lần khi
/// thầy bấm tạo mã).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherPasswordStatus {
    pub password_set: bool,
    pub pairing_active: bool,
    pub pairing_expires_in_secs: u64,
    pub pairing_attempts_left: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCodeInfo {
    pub code: String,
    pub expires_in_secs: u64,
    pub room_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTeacherPasswordOutcome {
    /// Máy đang kết nối đã nhận gói hash mới (áp dụng trong bộ nhớ).
    pub pushed: usize,
    /// Máy đang kết nối nhưng agent cũ chưa hiểu gói hash mới.
    pub skipped_old_agent: usize,
    /// Máy đang kết nối nhưng gửi gói thất bại (kết nối vừa đứt).
    pub push_failed: usize,
    pub online: usize,
}

impl TeacherServerHandle {
    pub fn teacher_password_status(&self) -> TeacherPasswordStatus {
        let mut guard = self
            .shared
            .teacher_password
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.expire_pairing();
        let (active, expires_in, attempts) = match &guard.pairing {
            Some(pairing) => (
                true,
                pairing
                    .expires_at
                    .saturating_duration_since(Instant::now())
                    .as_secs(),
                pairing.attempts_left,
            ),
            None => (false, 0, 0),
        };
        TeacherPasswordStatus {
            password_set: guard.hash.is_some(),
            pairing_active: active,
            pairing_expires_in_secs: expires_in,
            pairing_attempts_left: attempts,
        }
    }

    /// Đặt/đặt lại mật khẩu giáo viên trên máy giáo viên: kiểm tra nhập
    /// lại khớp, băm PBKDF2, lưu hash vào `server_data`, hủy mã ghép nối
    /// đang chờ và đẩy hash mới cho các máy học sinh đang kết nối (agent
    /// mới áp dụng ngay trong bộ nhớ). Máy đã cài mà đang tắt/agent cũ
    /// giữ hash cũ cho tới khi ghép nối hoặc cài lại bằng mã mới — giao
    /// diện phải nói rõ điều này, không hứa cập nhật toàn bộ.
    pub fn set_teacher_password(
        &self,
        password: &str,
        confirm_password: &str,
    ) -> Result<SetTeacherPasswordOutcome, String> {
        if password != confirm_password {
            return Err(
                "Hai ô mật khẩu chưa giống nhau. Thầy nhập lại cho khớp giúp em.".to_string(),
            );
        }
        validate_new_password(password)?;
        // Băm ngoài khóa (600k vòng PBKDF2) để không chặn claim/API khác.
        let hash = hash_password(password)?;
        {
            let mut guard = self
                .shared
                .teacher_password
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // Lưu đĩa trước, cập nhật bộ nhớ sau: ghi lỗi thì mật khẩu
            // cũ vẫn nguyên vẹn cả trên đĩa lẫn trong bộ nhớ.
            save_teacher_password_hash(&self.shared.data_dir, &hash)?;
            guard.hash = Some(hash.clone());
            guard.pairing = None;
        }
        // Đẩy hash mới cho máy đang kết nối của phòng hiện tại. Chỉ gửi
        // cho agent quảng bá khả năng tương ứng; agent cũ nhận tag lạ sẽ
        // ngắt phiên nên tuyệt đối không gửi thử.
        let generation = active_room_snapshot(&self.shared).generation;
        let writers: Vec<(bool, Arc<Mutex<StationWriter>>)> = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard
                .values()
                .filter(|st| st.ready && st.room_generation == generation)
                .map(|st| {
                    (
                        st.agent_capabilities & AGENT_CAP_TEACHER_PASSWORD_HASH != 0,
                        Arc::clone(&st.writer),
                    )
                })
                .collect()
        };
        let online = writers.len();
        let mut outcome = SetTeacherPasswordOutcome {
            pushed: 0,
            skipped_old_agent: 0,
            push_failed: 0,
            online,
        };
        for (capable, writer) in writers {
            if !capable {
                outcome.skipped_old_agent += 1;
                continue;
            }
            let packet = TeacherPacket::SetTeacherPasswordHash {
                request_id: self.shared.next_conn_id.fetch_add(1, Ordering::SeqCst),
                password_hash: hash.clone(),
            };
            match write_teacher_packet(&writer, &packet) {
                Ok(()) => outcome.pushed += 1,
                Err(_) => outcome.push_failed += 1,
            }
        }
        record_connection_event_kind(
            &self.shared,
            "",
            "",
            "teacher-password",
            &format!(
                "Giáo viên đã đặt lại mật khẩu bảo vệ; đã đẩy hash mới cho {}/{} máy đang kết nối ({} máy agent cũ, {} máy gửi lỗi). Máy đang tắt giữ mật khẩu cũ cho tới khi ghép nối/cài lại.",
                outcome.pushed, outcome.online, outcome.skipped_old_agent, outcome.push_failed
            ),
        );
        Ok(outcome)
    }

    /// Tạo mã ghép nối 6 số dùng một lần (~10 phút). Tạo mã mới hủy mã
    /// cũ ngay. Bắt buộc đã đặt mật khẩu giáo viên trước.
    pub fn generate_pairing_code(&self) -> Result<PairingCodeInfo, String> {
        let room = active_room_snapshot(&self.shared);
        let code = generate_pairing_code();
        let mut guard = self
            .shared
            .teacher_password
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.hash.is_none() {
            return Err(
                "Thầy chưa đặt mật khẩu giáo viên trên máy này. Hãy đặt mật khẩu trước, rồi mới tạo mã ghép nối để cài máy học sinh."
                    .to_string(),
            );
        }
        guard.pairing = Some(ActivePairing {
            code: code.clone(),
            expires_at: Instant::now() + Duration::from_secs(PAIRING_CODE_TTL_SECS),
            attempts_left: PAIRING_MAX_ATTEMPTS,
            room_generation: room.generation,
        });
        Ok(PairingCodeInfo {
            code,
            expires_in_secs: PAIRING_CODE_TTL_SECS,
            room_name: room.name,
        })
    }

    /// Hủy mã ghép nối đang chờ. Trả về true nếu có mã bị hủy.
    pub fn cancel_pairing_code(&self) -> bool {
        let mut guard = self
            .shared
            .teacher_password
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.expire_pairing();
        guard.pairing.take().is_some()
    }
}

/// Xử lý một `PairingClaim` trong bắt tay TCP. Trả gói kết quả cùng cờ
/// chấp nhận và lý do ghi nhật ký (không chứa mã ghép nối/hash/mật khẩu).
///
/// Toàn bộ kiểm tra + trừ lượt thử + tiêu thụ mã diễn ra trong một khóa
/// trạng thái, kể cả vòng PBKDF2: các claim song song không thể lách
/// giới hạn số lần thử, và một mã chỉ dùng được đúng một lần. Cái giá là
/// claim sai làm các claim khác chờ ~thời gian một vòng PBKDF2; sau
/// `PAIRING_MAX_ATTEMPTS` lần sai mã tự hủy và claim tiếp theo bị từ
/// chối ngay không tốn PBKDF2 nữa.
pub(super) fn handle_pairing_claim(
    shared: &ServerShared,
    claim_id: &str,
    client_nonce: &str,
    proof: &str,
    server_nonce: &str,
) -> (TeacherPacket, bool, String) {
    let result = |accepted, reason_code, attempts_left, message: String, sealed| {
        (
            TeacherPacket::PairingResult {
                accepted,
                reason_code,
                attempts_left,
                message,
                server_nonce: server_nonce.to_string(),
                sealed_password_hash: sealed,
            },
            accepted,
        )
    };
    let nonce_ok = hex_decode(client_nonce)
        .map(|n| (16..=64).contains(&n.len()))
        .unwrap_or(false);
    let proof_ok_format = proof.len() == 64 && proof.bytes().all(|b| b.is_ascii_hexdigit());
    if !validate_machine_id(claim_id) || !nonce_ok || !proof_ok_format {
        let (packet, accepted) = result(
            false,
            PAIRING_NO_ACTIVE_CODE,
            0,
            "Yêu cầu ghép nối không hợp lệ. Thầy mở lại bộ cài trên máy học sinh và thử lại."
                .to_string(),
            Vec::new(),
        );
        return (
            packet,
            accepted,
            "Yêu cầu ghép nối không hợp lệ (claim_id/nonce/proof sai định dạng).".to_string(),
        );
    }

    let room = active_room_snapshot(shared);
    let mut guard = shared
        .teacher_password
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.expire_pairing();
    let stored_hash = guard.hash.clone();
    // Luồng mới 30/12/2026: chọn đúng phòng + mã phòng 4 ký tự là tự
    // vào, không cần mã ghép nối/phê duyệt. Bộ cài chứng minh biết khóa
    // phòng dẫn xuất; máy giáo viên trả bản băm mật khẩu kèm khóa công
    // khai ký cập nhật đã niêm phong để bộ cài ghim. Sai mã bị chống dò
    // theo IP ở tầng session.
    {
        let verifier = PairingClaimVerifier::new(
            &room.derived_key,
            &room.derived_key,
            client_nonce,
            server_nonce,
        );
        if verifier.verify(claim_id, proof) {
            // Đúng mã phòng nhưng máy giáo viên chưa đặt mật khẩu: báo
            // đúng nguyên nhân (bộ cài cài thủ công thử ghim khóa sẽ
            // hiện hướng dẫn này) và không tính là sai mã phòng.
            let Some(hash) = stored_hash.clone() else {
                let (packet, accepted) = result(
                    false,
                    PAIRING_PASSWORD_NOT_SET,
                    0,
                    "Đúng phòng, đúng mã phòng nhưng máy giáo viên chưa đặt mật khẩu bảo vệ nên chưa gửi được cấu hình và khóa công khai cập nhật để ghim. Thầy đặt mật khẩu trên máy giáo viên (Cài đặt > Mật khẩu GV & ghép nối) rồi cài lại máy học sinh.".to_string(),
                    Vec::new(),
                );
                return (
                    packet,
                    accepted,
                    "Ghép nối bằng mã phòng bị từ chối: máy giáo viên chưa đặt mật khẩu."
                        .to_string(),
                );
            };
            // Kèm khóa công khai ký cập nhật để bộ cài quyền quản trị
            // ghim trên máy học sinh; khóa riêng không rời máy này.
            let sealed = verifier.seal_password_hash_and_update_key(
                &hash,
                &shared.update_signing_key.public_key_hex(),
            );
            let (packet, accepted) = result(true, PAIRING_OK, 0,
                "Đúng phòng, đúng mã phòng. Bộ cài đã nhận cấu hình mật khẩu giáo viên và khóa công khai cập nhật để ghim.".to_string(), sealed);
            return (packet, accepted,
                "Máy học sinh vào phòng bằng mã phòng 4 ký tự; đã gửi bản băm mật khẩu giáo viên và khóa công khai cập nhật để bộ cài ghim.".to_string());
        }
    }
    let Some(active) = guard.pairing.as_mut() else {
        let (packet, accepted) = result(
            false,
            PAIRING_NO_ACTIVE_CODE,
            0,
            "Mã ghép nối không còn hiệu lực (chưa tạo, đã dùng, đã hết hạn hoặc đã bị hủy). Thầy tạo mã mới trên máy giáo viên: Cài đặt > Mật khẩu GV & ghép nối > Tạo mã ghép nối, rồi nhập mã mới trên máy học sinh."
                .to_string(),
            Vec::new(),
        );
        return (
            packet,
            accepted,
            "Ghép nối bị từ chối: không có mã ghép nối đang hoạt động.".to_string(),
        );
    };
    if active.room_generation != room.generation {
        guard.pairing = None;
        let (packet, accepted) = result(
            false,
            PAIRING_NO_ACTIVE_CODE,
            0,
            "Phòng đã chuyển nên mã ghép nối cũ không còn hiệu lực. Thầy tạo mã mới cho phòng hiện tại rồi thử lại."
                .to_string(),
            Vec::new(),
        );
        return (
            packet,
            accepted,
            "Ghép nối bị từ chối: mã thuộc phòng cũ, đã hủy.".to_string(),
        );
    }
    let Some(hash) = stored_hash else {
        let attempts_left = active.attempts_left;
        let (packet, accepted) = result(
            false,
            PAIRING_PASSWORD_NOT_SET,
            attempts_left,
            "Máy giáo viên chưa đặt mật khẩu bảo vệ nên chưa ghép nối được. Thầy đặt mật khẩu trên máy giáo viên trước: Cài đặt > Mật khẩu GV & ghép nối."
                .to_string(),
            Vec::new(),
        );
        return (
            packet,
            accepted,
            "Ghép nối bị từ chối: máy giáo viên chưa đặt mật khẩu.".to_string(),
        );
    };

    let verifier =
        PairingClaimVerifier::new(&room.derived_key, &active.code, client_nonce, server_nonce);
    if !verifier.verify(claim_id, proof) {
        active.attempts_left = active.attempts_left.saturating_sub(1);
        let attempts_left = active.attempts_left;
        if attempts_left == 0 {
            guard.pairing = None;
        }
        let message = if attempts_left == 0 {
            "Mã ghép nối hoặc mã phòng chưa đúng và mã ghép nối đã bị hủy vì nhập sai quá nhiều lần. Thầy kiểm tra lại tên phòng, mã phòng, rồi tạo mã ghép nối mới trên máy giáo viên."
                .to_string()
        } else {
            format!(
                "Mã ghép nối hoặc mã phòng chưa đúng. Thầy kiểm tra lại tên phòng, mã phòng và mã ghép nối 6 số (còn {attempts_left} lần thử trước khi mã bị hủy)."
            )
        };
        let (packet, accepted) = result(
            false,
            PAIRING_WRONG_CODE,
            attempts_left,
            message,
            Vec::new(),
        );
        return (
            packet,
            accepted,
            format!(
                "Ghép nối bị từ chối: mã ghép nối/mã phòng chưa đúng, còn {attempts_left} lần thử."
            ),
        );
    }

    // Đúng mã: tiêu thụ ngay (một lần duy nhất) rồi mới niêm phong hash
    // kèm khóa công khai ký cập nhật để bộ cài ghim.
    guard.pairing = None;
    let sealed = verifier
        .seal_password_hash_and_update_key(&hash, &shared.update_signing_key.public_key_hex());
    let (packet, accepted) = result(
        true,
        PAIRING_OK,
        0,
        "Ghép nối đạt. Bộ cài đã nhận cấu hình mật khẩu giáo viên và khóa công khai cập nhật để ghim.".to_string(),
        sealed,
    );
    (
        packet,
        accepted,
        "Ghép nối đạt: bộ cài máy học sinh đã nhận hash mật khẩu giáo viên và khóa công khai cập nhật để ghim (mã ghép nối đã dùng một lần và bị hủy)."
            .to_string(),
    )
}
