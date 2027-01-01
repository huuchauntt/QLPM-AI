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
    let pairingPollTimer = null;
    // Last server-reported pairing state, so polling while the panel is
    // open can spot the active -> inactive transition that means the
    // code was just used on a student PC.
    let pairingServerActive = false;
    let pairingLastAttemptsLeft = null;
    // False when a code is active on the server but its digits are not
    // on screen (generated earlier; server never re-shows it).
    let pairingCodeKnown = false;
    // True while WE cancel/replace/reset the code ourselves: that
    // transition must not be reported as "code used".
    let pairingSuppressUsed = false;

    function setPairingStatus(text, isError = false, isSuccess = false) {
      const el = document.getElementById("pairing-status");
      if (!el) return;
      el.textContent = text || "";
      el.classList.toggle("pairing-error", !!isError);
      el.classList.toggle("pairing-success", !!isSuccess && !isError);
    }

    function pairingPanelIsOpen() {
      const panel = document.getElementById("pairing-panel");
      return !!panel && !panel.classList.contains("hidden");
    }

    function stopPairingPoll() {
      if (pairingPollTimer) {
        clearInterval(pairingPollTimer);
        pairingPollTimer = null;
      }
    }

    // While the panel stays open, poll the pairing status so installing
    // a whole room is hands-free: code used -> notice + next code.
    // The tick self-stops when the panel was closed by any path
    // (Đóng, Escape, opening another menu/panel via closeAllPopups).
    function startPairingPoll() {
      stopPairingPoll();
      pairingPollTimer = setInterval(() => {
        if (!pairingPanelIsOpen()) { stopPairingPoll(); return; }
        if (pairingBusy) return;
        loadTeacherPasswordStatus({ fromPoll: true });
      }, 2000);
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
        pairingCodeKnown = false;
        stopPairingCountdown();
        display.textContent = "— — —";
        display.classList.remove("pairing-code-live");
        el.textContent = "Chưa có mã dự phòng. Bình thường không cần mã này: máy học sinh chỉ nhập mã phòng 4 ký tự.";
        return;
      }
      const leftSecs = Math.ceil(leftMs / 1000);
      const mm = Math.floor(leftSecs / 60);
      const ss = String(leftSecs % 60).padStart(2, "0");
      el.textContent = pairingCodeKnown
        ? `Mã dùng một lần, còn hiệu lực ${mm}:${ss}. Nhập mã này trên máy học sinh rồi bấm CÀI ĐẶT.`
        : `Đang có một mã ghép nối chờ dùng (còn hiệu lực ${mm}:${ss}${pairingLastAttemptsLeft !== null ? `, còn ${pairingLastAttemptsLeft} lần thử` : ""}). Mã không hiện lại vì bảo mật; quên mã thì bấm Tạo mã ghép nối để tạo mã mới.`;
    }

    function startPairingCountdown(expiresInSecs) {
      pairingExpiresAtMs = Date.now() + Math.max(0, Number(expiresInSecs) || 0) * 1000;
      stopPairingCountdown();
      renderPairingCountdown();
      pairingCountdownTimer = setInterval(renderPairingCountdown, 1000);
    }

    function demoPairingGuard(actionText) {
      if (liveMode && !forceDemoPreview) return false;
      stopPairingPoll();
      pairingExpiresAtMs = 0;
      pairingServerActive = false;
      pairingCodeKnown = false;
      renderPairingCountdown();
      const state = document.getElementById("teacher-password-state");
      if (state) {
        state.textContent = "Demo · dữ liệu giả";
        state.classList.remove("pairing-state-ok");
        state.classList.add("pairing-state-warn");
      }
      const countdown = document.getElementById("pairing-code-countdown");
      if (countdown) countdown.textContent =
        "Demo · dữ liệu giả: không tạo mã ghép nối thật, không hiện mã phòng/mật khẩu thật. Cài máy thật: quay lại Live Server, máy học sinh chọn đúng tên phòng và nhập mã phòng 4 ký tự.";
      ["teacher-password-input", "teacher-password-confirm-input", "teacher-password-show", "btn-teacher-password-save", "btn-pairing-generate", "btn-pairing-cancel"].forEach(id => {
        const el = document.getElementById(id);
        if (el) { el.disabled = true; el.title = "Demo · dữ liệu giả: không đặt mật khẩu/tạo mã thật trong Demo"; }
      });
      const display = document.getElementById("pairing-code-display");
      if (display) { display.textContent = "MẪU · GIẢ"; display.classList.remove("pairing-code-live"); }
      setPairingStatus(`Demo · dữ liệu giả: ${actionText} chỉ xem giao diện, không chạy thật và không gửi tới máy thật. Thầy quay lại Live Server để thao tác thật.`, true);
      return true;
    }
    async function loadTeacherPasswordStatus(options = {}) {
      if (demoPairingGuard("panel Cài máy HS")) return null;
      ["teacher-password-input", "teacher-password-confirm-input", "teacher-password-show", "btn-teacher-password-save", "btn-pairing-generate", "btn-pairing-cancel"].forEach(id => {
        const el = document.getElementById(id);
        if (el) el.disabled = false;
      });
      const fromPoll = !!options.fromPoll;
      try {
        const data = await pairingRequest("/api/settings/teacher-password");
        const wasActive = pairingServerActive || pairingExpiresAtMs > Date.now();
        const prevAttemptsLeft = pairingLastAttemptsLeft;
        pairingServerActive = !!data.pairing_active;
        pairingLastAttemptsLeft = data.pairing_active
          ? Number(data.pairing_attempts_left) : null;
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
        if (data.pairing_active) {
          pairingSuppressUsed = false;
          if (!pairingExpiresAtMs) {
            // A code generated earlier is still waiting, but the server
            // never re-shows it: only its remaining time/attempts.
            pairingCodeKnown = false;
            startPairingCountdown(data.pairing_expires_in_secs);
            const el = document.getElementById("pairing-code-countdown");
            if (el) {
              el.textContent = `Đang có một mã ghép nối chờ dùng (còn khoảng ${Math.ceil((data.pairing_expires_in_secs || 0) / 60)} phút, còn ${data.pairing_attempts_left} lần thử). Mã không hiện lại vì bảo mật; quên mã thì bấm Tạo mã ghép nối để tạo mã mới.`;
            }
          } else {
            // Keep the local countdown in step with the server clock.
            pairingExpiresAtMs = Date.now()
              + Math.max(0, Number(data.pairing_expires_in_secs) || 0) * 1000;
            renderPairingCountdown();
          }
        } else if (wasActive && !pairingSuppressUsed && pairingPanelIsOpen()) {
          const msLeft = pairingExpiresAtMs - Date.now();
          pairingExpiresAtMs = 0;
          renderPairingCountdown();
          if (msLeft > 1500 && prevAttemptsLeft !== null && prevAttemptsLeft <= 1) {
            // Disappeared early with only one attempt left: it was
            // either used or burned by a final wrong entry — do not
            // auto-issue another code on a guess.
            setPairingStatus("Mã ghép nối không còn hiệu lực (đã được dùng, hoặc nhập sai quá số lần cho phép). Thầy kiểm tra máy học sinh; cài máy tiếp theo thì bấm Tạo mã ghép nối.", true);
            addLog("alert", "Mã ghép nối không còn hiệu lực (đã dùng hoặc nhập sai quá số lần); chưa tự tạo mã mới.");
          } else if (msLeft > 1500) {
            // Vanished well before expiry: a student PC just used it.
            const el = document.getElementById("pairing-code-countdown");
            if (el) el.textContent = "Mã vừa rồi đã được dùng cho một máy học sinh. Đang tạo mã mới cho máy tiếp theo...";
            setPairingStatus("Mã ghép nối đã được dùng — máy học sinh đã ghép nối xong. Đang tạo mã mới cho máy tiếp theo...", false, true);
            addLog("info", "Mã ghép nối đã được dùng cho một máy học sinh; tự tạo mã mới cho máy tiếp theo.");
            await generatePairingCode({ afterUsed: true });
          } else {
            setPairingStatus("Mã ghép nối đã hết hạn. Thầy bấm Tạo mã ghép nối để lấy mã mới.", true);
          }
        }
        pairingSuppressUsed = false;
        if (!pairingPasswordSet && !fromPoll) {
          setPairingStatus("Thầy đặt mật khẩu giáo viên trước. Cài máy học sinh chỉ cần mã phòng 4 ký tự; mã ghép nối chỉ là dự phòng.");
        }
        return data;
      } catch (e) {
        // Poll failures stay silent (next tick retries); an explicit
        // load still tells the teacher what happened.
        if (!fromPoll) {
          setPairingStatus(`Chưa đọc được trạng thái mật khẩu: ${e.message}`, true);
        }
        return null;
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
      if (willOpen) {
        loadTeacherPasswordStatus();
        if (liveMode && !forceDemoPreview) startPairingPoll();
      } else {
        stopPairingPoll();
      }
    }

    function toggleTeacherPasswordVisibility(checkbox) {
      const type = checkbox.checked ? "text" : "password";
      document.getElementById("teacher-password-input").type = type;
      document.getElementById("teacher-password-confirm-input").type = type;
    }

    async function setTeacherPassword() {
      if (demoPairingGuard("đặt mật khẩu giáo viên")) return;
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
      // Saving the password cancels any waiting code on the server:
      // that is our own doing, not a student using the code.
      pairingSuppressUsed = true;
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
        pairingServerActive = false;
        pairingLastAttemptsLeft = null;
        renderPairingCountdown();
        setPairingStatus(data.message || "Đã lưu mật khẩu giáo viên.", false, true);
        addLog("info", data.message || "Đã lưu mật khẩu giáo viên.");
        await loadTeacherPasswordStatus();
      } catch (e) {
        pairingSuppressUsed = false;
        setPairingStatus(e.message, true);
      } finally {
        pairingBusy = false;
      }
    }

    async function generatePairingCode(options = {}) {
      if (demoPairingGuard("tạo mã ghép nối")) return false;
      if (pairingBusy) return false;
      const afterUsed = !!options.afterUsed;
      pairingBusy = true;
      // Generating replaces any waiting code: not a "code used" event.
      pairingSuppressUsed = true;
      if (!afterUsed) setPairingStatus("Đang tạo mã ghép nối...");
      try {
        const data = await pairingRequest("/api/settings/pairing-code", {});
        const display = document.getElementById("pairing-code-display");
        if (display) {
          display.textContent = formatPairingCode(data.code);
          display.classList.add("pairing-code-live");
        }
        pairingServerActive = true;
        pairingLastAttemptsLeft = 5;
        pairingCodeKnown = true;
        pairingSuppressUsed = false;
        startPairingCountdown(data.expires_in_secs);
        setPairingStatus(afterUsed
          ? `Mã trước đã được dùng — đã tạo mã mới cho phòng ${data.room_name || ""}. Nhập mã mới trên máy học sinh tiếp theo; giữ bảng này mở, mã dùng xong sẽ tự tạo mã kế tiếp. Cài đủ máy thì bấm Hủy mã.`
          : `Đã tạo mã ghép nối cho phòng ${data.room_name || ""}. Nhập mã trên đúng một máy học sinh; giữ bảng này mở, mã dùng xong sẽ tự tạo mã mới cho máy tiếp theo.`,
          false, afterUsed);
        return true;
      } catch (e) {
        pairingSuppressUsed = false;
        setPairingStatus(afterUsed
          ? `Mã trước đã được dùng, nhưng chưa tạo được mã mới: ${e.message} Thầy bấm Tạo mã ghép nối để lấy mã cho máy tiếp theo.`
          : e.message, true);
        return false;
      } finally {
        pairingBusy = false;
      }
    }

    async function cancelPairingCode() {
      if (demoPairingGuard("hủy mã ghép nối")) return;
      if (pairingBusy) return;
      pairingBusy = true;
      pairingSuppressUsed = true;
      try {
        const data = await pairingRequest("/api/settings/pairing-code/cancel", {});
        pairingExpiresAtMs = 0;
        pairingServerActive = false;
        pairingLastAttemptsLeft = null;
        pairingSuppressUsed = false;
        renderPairingCountdown();
        setPairingStatus(data.cancelled
          ? "Đã hủy mã ghép nối đang chờ."
          : "Không có mã ghép nối nào đang chờ.");
      } catch (e) {
        pairingSuppressUsed = false;
        setPairingStatus(e.message, true);
      } finally {
        pairingBusy = false;
      }
    }
