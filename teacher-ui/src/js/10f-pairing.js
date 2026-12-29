    // === TEACHER PASSWORD + ONE-TIME PAIRING CODE ===
    // The teacher sets the protection password once here (server stores
    // only its PBKDF2 hash in server_data), then generates a 6-digit
    // single-use pairing code per student PC install. The installer
    // receives only the sealed hash; the password itself is never typed
    // on a student machine and never shown again. Desktop-only on the
    // server side too (Mobile LAN gets 403 for these routes).
    let pairingBusy = false;
    let pairingPasswordSet = false;
    let pairingExpiresAtMs = 0;
    let pairingCountdownTimer = null;

    function setPairingStatus(text, isError = false) {
      const el = document.getElementById("pairing-status");
      if (!el) return;
      el.textContent = text || "";
      el.classList.toggle("pairing-error", !!isError);
    }

    async function pairingRequest(path, body = null) {
      const opts = { cache: "no-store", headers: authHeaders() };
      if (body !== null) {
        opts.method = "POST";
        opts.headers = authHeaders({ "Content-Type": "application/json" });
        opts.body = JSON.stringify(body);
      }
      const res = await fetch(`${API_BASE}${path}`, opts);
      let data = null;
      try { data = await res.json(); } catch (e) { /* non-JSON error */ }
      if (!res.ok || !data || data.ok === false) {
        throw new Error((data && data.error) || `Máy giáo viên trả lỗi HTTP ${res.status}.`);
      }
      return data;
    }

    function formatPairingCode(code) {
      const digits = String(code || "").replace(/\D/g, "");
      return digits.length === 6 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : "— — —";
    }

    function stopPairingCountdown() {
      if (pairingCountdownTimer) {
        clearInterval(pairingCountdownTimer);
        pairingCountdownTimer = null;
      }
    }

    function renderPairingCountdown() {
      const el = document.getElementById("pairing-code-countdown");
      const display = document.getElementById("pairing-code-display");
      if (!el || !display) return;
      const leftMs = pairingExpiresAtMs - Date.now();
      if (!pairingExpiresAtMs || leftMs <= 0) {
        pairingExpiresAtMs = 0;
        stopPairingCountdown();
        display.textContent = "— — —";
        display.classList.remove("pairing-code-live");
        el.textContent = "Chưa có mã đang hoạt động. Bấm Tạo mã ghép nối khi chuẩn bị cài một máy học sinh.";
        return;
      }
      const leftSecs = Math.ceil(leftMs / 1000);
      const mm = Math.floor(leftSecs / 60);
      const ss = String(leftSecs % 60).padStart(2, "0");
      el.textContent = `Mã dùng một lần, còn hiệu lực ${mm}:${ss}. Nhập mã này trên máy học sinh rồi bấm CÀI ĐẶT.`;
    }

    function startPairingCountdown(expiresInSecs) {
      pairingExpiresAtMs = Date.now() + Math.max(0, Number(expiresInSecs) || 0) * 1000;
      stopPairingCountdown();
      renderPairingCountdown();
      pairingCountdownTimer = setInterval(renderPairingCountdown, 1000);
    }

    async function loadTeacherPasswordStatus() {
      try {
        const data = await pairingRequest("/api/settings/teacher-password");
        pairingPasswordSet = !!data.password_set;
        const state = document.getElementById("teacher-password-state");
        if (state) {
          state.textContent = pairingPasswordSet
            ? "Đã đặt mật khẩu"
            : "Chưa đặt mật khẩu";
          state.classList.toggle("pairing-state-ok", pairingPasswordSet);
          state.classList.toggle("pairing-state-warn", !pairingPasswordSet);
        }
        const saveBtn = document.getElementById("btn-teacher-password-save");
        if (saveBtn) saveBtn.textContent = pairingPasswordSet ? "Đặt lại mật khẩu" : "Lưu mật khẩu";
        if (!pairingExpiresAtMs && data.pairing_active) {
          // A code generated earlier is still waiting, but the server
          // never re-shows it: only its remaining time/attempts.
          startPairingCountdown(data.pairing_expires_in_secs);
          const el = document.getElementById("pairing-code-countdown");
          if (el) {
            el.textContent = `Đang có một mã ghép nối chờ dùng (còn khoảng ${Math.ceil((data.pairing_expires_in_secs || 0) / 60)} phút, còn ${data.pairing_attempts_left} lần thử). Mã không hiện lại vì bảo mật; quên mã thì bấm Tạo mã ghép nối để tạo mã mới.`;
          }
        }
        if (!pairingPasswordSet) {
          setPairingStatus("Thầy đặt mật khẩu giáo viên trước, rồi mới tạo mã ghép nối để cài máy học sinh.");
        }
      } catch (e) {
        setPairingStatus(`Chưa đọc được trạng thái mật khẩu: ${e.message}`, true);
      }
    }

    async function togglePairingPanel() {
      const panel = document.getElementById("pairing-panel");
      if (!panel) return;
      if (IS_MOBILE_LAN) {
        await showNoticeModal({
          title: "Chỉ thao tác trên máy giáo viên",
          message: "Đặt mật khẩu giáo viên và tạo mã ghép nối chỉ làm trên máy giáo viên, không làm từ điện thoại.",
        });
        return;
      }
      const willOpen = panel.classList.contains("hidden");
      if (willOpen) closeAllPopups("pairing-panel");
      panel.classList.toggle("hidden", !willOpen);
      if (willOpen) loadTeacherPasswordStatus();
    }

    function toggleTeacherPasswordVisibility(checkbox) {
      const type = checkbox.checked ? "text" : "password";
      document.getElementById("teacher-password-input").type = type;
      document.getElementById("teacher-password-confirm-input").type = type;
    }

    async function setTeacherPassword() {
      if (pairingBusy) return;
      const password = document.getElementById("teacher-password-input").value;
      const confirmPassword = document.getElementById("teacher-password-confirm-input").value;
      if (password.length < 10) {
        setPairingStatus("Mật khẩu giáo viên cần dài ít nhất 10 ký tự.", true);
        return;
      }
      if (password !== confirmPassword) {
        setPairingStatus("Hai ô mật khẩu chưa giống nhau. Thầy nhập lại cho khớp giúp em.", true);
        return;
      }
      const ok = await showConfirmModal({
        title: pairingPasswordSet ? "Đặt lại mật khẩu giáo viên?" : "Lưu mật khẩu giáo viên?",
        message: pairingPasswordSet
          ? "Máy học sinh đang kết nối sẽ nhận mật khẩu mới ngay cho mở khóa khẩn cấp.\n\nMáy đang tắt, agent cũ, và việc gỡ cài đặt/khởi động lại vẫn dùng mật khẩu CŨ cho tới khi ghép nối hoặc cài lại bằng mã ghép nối mới. Mã ghép nối đang chờ (nếu có) sẽ bị hủy.\n\nThầy chắc chắn đặt lại mật khẩu?"
          : "Mật khẩu này dùng để mở khóa khẩn cấp và gỡ cài đặt trên máy học sinh. Chương trình chỉ lưu bản băm, không xem lại được mật khẩu gốc.\n\nThầy chắc chắn lưu mật khẩu này?",
        confirmText: pairingPasswordSet ? "Đặt lại mật khẩu" : "Lưu mật khẩu",
        danger: pairingPasswordSet,
      });
      if (!ok) return;
      pairingBusy = true;
      setPairingStatus("Đang lưu mật khẩu và đẩy tới các máy đang kết nối...");
      try {
        const data = await pairingRequest("/api/settings/teacher-password", {
          password,
          confirm_password: confirmPassword,
          confirm: true,
        });
        document.getElementById("teacher-password-input").value = "";
        document.getElementById("teacher-password-confirm-input").value = "";
        pairingExpiresAtMs = 0;
        renderPairingCountdown();
        setPairingStatus(data.message || "Đã lưu mật khẩu giáo viên.");
        addLog("info", data.message || "Đã lưu mật khẩu giáo viên.");
        await loadTeacherPasswordStatus();
      } catch (e) {
        setPairingStatus(e.message, true);
      } finally {
        pairingBusy = false;
      }
    }

    async function generatePairingCode() {
      if (pairingBusy) return;
      pairingBusy = true;
      setPairingStatus("Đang tạo mã ghép nối...");
      try {
        const data = await pairingRequest("/api/settings/pairing-code", {});
        const display = document.getElementById("pairing-code-display");
        if (display) {
          display.textContent = formatPairingCode(data.code);
          display.classList.add("pairing-code-live");
        }
        startPairingCountdown(data.expires_in_secs);
        setPairingStatus(`Đã tạo mã ghép nối cho phòng ${data.room_name || ""}. Nhập mã trên đúng một máy học sinh; cài máy tiếp theo thầy tạo mã mới.`);
      } catch (e) {
        setPairingStatus(e.message, true);
      } finally {
        pairingBusy = false;
      }
    }

    async function cancelPairingCode() {
      if (pairingBusy) return;
      pairingBusy = true;
      try {
        const data = await pairingRequest("/api/settings/pairing-code/cancel", {});
        pairingExpiresAtMs = 0;
        renderPairingCountdown();
        setPairingStatus(data.cancelled
          ? "Đã hủy mã ghép nối đang chờ."
          : "Không có mã ghép nối nào đang chờ.");
      } catch (e) {
        setPairingStatus(e.message, true);
      } finally {
        pairingBusy = false;
      }
    }
