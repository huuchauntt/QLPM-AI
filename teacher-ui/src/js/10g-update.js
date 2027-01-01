    // === CẬP NHẬT MÁY HỌC SINH TỪ MÁY GIÁO VIÊN ===
    let updatePollTimer = null;
    let updatePackageState = null;
    let updateExamBlocker = null;
    const UPDATE_STATE_LABELS = {
      queued: "Chờ", downloading: "Đang tải", staged: "Đã tải, chờ áp dụng",
      applying: "Đang áp dụng", done: "Xong", failed: "Lỗi",
      paused: "Tạm dừng", cancelled: "Đã hủy", rolled_back: "Đã quay về bản cũ"
    };

    function updatePanelIsOpen() {
      const panel = document.getElementById("update-panel");
      return !!panel && !panel.classList.contains("hidden");
    }

    async function toggleUpdatePanel() {
      const panel = document.getElementById("update-panel");
      if (!panel) return;
      if (updatePanelIsOpen()) {
        panel.classList.add("hidden");
        if (updatePollTimer) { clearInterval(updatePollTimer); updatePollTimer = null; }
        return;
      }
      closeAllPopups("update-panel");
      panel.classList.remove("hidden");
      await loadUpdateStatus();
      if (updatePollTimer) clearInterval(updatePollTimer);
      updatePollTimer = setInterval(() => {
        if (!updatePanelIsOpen()) { clearInterval(updatePollTimer); updatePollTimer = null; return; }
        loadUpdateStatus();
      }, 2000);
    }

    // Ca kiểm tra đang chặn cập nhật: hiện rõ lớp/trạng thái/số chưa
    // thu kèm nút mở ĐÚNG ca đó, và khóa Bắt đầu/Thử lại tới khi ca
    // thu/kết thúc (đợt đang chờ tự chạy lại sau ca ở máy chủ).
    function renderUpdateExamBlocker(blocker) {
      updateExamBlocker = blocker || null;
      const box = document.getElementById("update-exam-blocker");
      const startBtn = document.getElementById("update-start");
      const retryBtn = document.getElementById("update-retry");
      if (retryBtn) retryBtn.disabled = !!updateExamBlocker;
      if (startBtn && updateExamBlocker) startBtn.disabled = true;
      if (!box) return;
      if (!updateExamBlocker) {
        box.classList.add("hidden");
        box.innerHTML = "";
        return;
      }
      const b = updateExamBlocker;
      const uncollected = Number(b.uncollected_count || 0) > 0
        ? `còn ${b.uncollected_count} học sinh chưa thu đủ bài`
        : "đã thu đủ bài nhưng ca chưa kết thúc";
      box.innerHTML =
        `<span><strong>Chưa cập nhật được:</strong> ca kiểm tra lớp ${escapeHtml(b.class_name || "")}` +
        `${b.room_name ? ` ở phòng ${escapeHtml(b.room_name)}` : ""} ${escapeHtml(b.state_label || "")}, ${uncollected}. ` +
        `Cập nhật sẽ khởi động lại máy giữa bài; thầy thu/kết thúc ca rồi cập nhật (đợt đang chờ sẽ tự chạy lại sau ca).</span>` +
        `<button type="button" class="exam-guard-open" onclick="openUpdateExamBlockerSession()" title="Mở đúng ca lớp ${escapeHtml(b.class_name || "")} ở tab Tổ chức &amp; Thu bài">Mở đúng ca lớp ${escapeHtml(b.class_name || "")}</button>`;
      box.classList.remove("hidden");
    }
    function openUpdateExamBlockerSession() {
      if (updateExamBlocker && typeof openExamBlockerSession === "function") {
        openExamBlockerSession(updateExamBlocker);
      }
    }

    function renderUpdatePackage(data) {
      updatePackageState = data || null;
      renderUpdateExamBlocker(data ? (data.exam_blocker || null) : updateExamBlocker);
      const card = document.getElementById("update-package-card");
      const startBtn = document.getElementById("update-start");
      const pickBtn = document.getElementById("update-pick-package");
      const adjacentBtn = document.getElementById("update-adjacent-package");
      const ready = !!(data && data.package_ready);
      const active = !!(data && data.active);
      const demo = !liveMode || forceDemoPreview;
      if (startBtn) startBtn.disabled = demo || !ready || active || !!updateExamBlocker;
      if (pickBtn) pickBtn.disabled = demo || active;
      if (adjacentBtn) adjacentBtn.disabled = demo || active;
      ["update-pause", "update-resume", "update-retry", "update-cancel", "update-mode", "update-delay"].forEach(id => {
        const el = document.getElementById(id);
        if (el) {
          el.disabled = demo;
          if (demo) el.title = "Demo · dữ liệu giả: không phát/tạm dừng/hủy cập nhật thật trong Demo";
        }
      });
      if (!card) return;
      if (!data) {
        card.className = "update-package-card is-error";
        card.textContent = "Chưa đọc được nguồn gói cập nhật.";
        return;
      }
      card.className = `update-package-card${ready ? "" : " is-error"}`;
      const sha = String(data.package_sha256 || "");
      const shaShort = sha ? `${sha.slice(0, 12)}…${sha.slice(-8)}` : "chưa có";
      card.innerHTML =
        `<strong>${data.demo ? "Gói cập nhật mẫu · dữ liệu giả (không phát thật)" : ready ? "Gói cập nhật sẵn sàng" : "Gói cập nhật chưa dùng được"}</strong>` +
        `<br>Nguồn: <code>${escapeHtml(data.package_source || data.package_path || "chưa chọn")}</code>` +
        `<br>Phiên bản gói: <strong>${escapeHtml(data.package_version || "chưa nhận diện")}</strong> · Máy giáo viên: ${escapeHtml(data.teacher_version || "")}` +
        (data.package_size ? ` · Dung lượng MayTram.exe: ${escapeHtml(formatBytes(data.package_size))}` : "") +
        `<br>SHA-256: <code title="${escapeHtml(sha)}">${escapeHtml(shaShort)}</code>` +
        (data.data_dir ? `<br>server_data đang dùng: <code>${escapeHtml(data.data_dir)}</code>` : "") +
        (!ready && data.package_message ? `<br>${escapeHtml(data.package_message)}` : "");
    }

    async function pickUpdatePackage() {
      if (!liveMode || forceDemoPreview) { addLog("alert", " Demo · dữ liệu giả: chọn file cập nhật không chạy thật trong Demo; quay lại Live Server để chọn file thật."); return; }
      try {
        const res = await postApi("/api/update/package/pick");
        if (res.cancelled) {
          addLog("info", " Thầy đã hủy chọn file cập nhật, giữ nguyên nguồn gói cũ.");
          if (res.status) renderUpdatePackage(res.status);
          return;
        }
        addLog("info", " Đã kiểm tra và nhớ file cập nhật máy học sinh đã chọn.");
        await loadUpdateStatus();
      } catch (err) {
        addLog("alert", ` Không chọn được file cập nhật: ${err.message}`);
        await loadUpdateStatus();
      }
    }

    async function useAdjacentUpdatePackage() {
      if (!liveMode || forceDemoPreview) { addLog("alert", " Demo · dữ liệu giả: đổi nguồn gói cập nhật không chạy thật trong Demo; quay lại Live Server để đổi nguồn thật."); return; }
      try {
        await postApi("/api/update/package/adjacent");
        addLog("info", " Đã chuyển sang MayTram.exe cạnh máy giáo viên.");
        await loadUpdateStatus();
      } catch (err) {
        addLog("alert", ` Không dùng được file cạnh máy giáo viên: ${err.message}`);
        await loadUpdateStatus();
      }
    }


    async function loadUpdateStatus() {
      const statusEl = document.getElementById("update-status");
      const listEl = document.getElementById("update-machine-list");
      const scopeEl = document.getElementById("update-scope");
      if (scopeEl) scopeEl.textContent = `${!liveMode || forceDemoPreview ? "Demo · dữ liệu giả · " : ""}Phạm vi hiện tại: ${commandScopeText()} (chưa chọn máy = cả phòng)`;
      if (!liveMode || forceDemoPreview) {
        if (statusEl) statusEl.textContent = "Demo · dữ liệu giả: danh sách 40 máy mẫu bên dưới chỉ để xem giao diện; không chọn file, không phát cập nhật tới máy thật.";
        renderUpdateExamBlocker(null);
        renderUpdatePackage({ demo: true, package_ready: true, active: false,
          package_source: "MayTram.exe mẫu trong Demo (không phải file thật)",
          package_version: "1.12.10", teacher_version: "1.12.10",
          package_size: 7340032, package_sha256: "demo00000000du-lieu-gia00000000",
          data_dir: "Demo (không có server_data thật)",
          package_message: "SHA-256/chữ ký thật chỉ kiểm tra ở Live Server." });
        if (listEl) {
          listEl.innerHTML = stations.map(s => {
            const state = s.status === "offline" ? "Mất kết nối"
              : (s.update_state ? (UPDATE_STATE_LABELS[s.update_state] || s.update_state) : "—");
            const supported = s.update_supported ? "" : " · chưa có bộ tự cập nhật";
            return `<div class="update-row"><strong>${escapeHtml(s.machine_number || s.machineId || "")}</strong>` +
              `<span>${escapeHtml(s.agent_version || "bản cũ")}${supported}</span>` +
              `<span>${escapeHtml(state)}${s.update_percent ? ` ${s.update_percent}%` : ""}</span>` +
              `<span class="update-row-msg">${escapeHtml(s.update_message || "Máy mẫu · dữ liệu giả")}</span></div>`;
          }).join("");
        }
        return;
      }
      try {
        const res = await fetch(`${API_BASE}/api/update/status`, { cache: "no-store", headers: authHeaders() });
        const data = await res.json();
        if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
        renderUpdatePackage(data);
        if (statusEl) {
          statusEl.textContent = data.exam_blocked
            ? "Đang có ca kiểm tra chưa thu đủ: cập nhật tạm chặn, thầy mở đúng ca ở khung vàng phía trên để thu/kết thúc ca."
            : data.active
            ? `Đang cập nhật lên ${data.version}${data.paused ? " (tạm dừng)" : ""}.`
            : (data.package_ready ? "Gói đã kiểm tra phiên bản, SHA-256 và chữ ký; sẵn sàng phát theo đợt 5 máy." : data.package_message);
        }
        if (listEl) {
          const jobById = {};
          (data.machines || []).forEach(m => { jobById[m.machine_id] = m; });
          const rows = stations.map(s => {
            const job = jobById[s.machineId];
            const state = job ? (UPDATE_STATE_LABELS[job.state] || job.state) : (s.update_state ? (UPDATE_STATE_LABELS[s.update_state] || s.update_state) : "—");
            const percent = job ? job.percent : (s.update_percent || 0);
            const message = job ? job.message : (s.update_message || "");
            const version = s.agent_version || "bản cũ";
            const supported = s.update_supported ? "" : " · chưa có bộ tự cập nhật";
            return `<div class="update-row"><strong>${escapeHtml(s.machine_number || s.machineId || "")}</strong>` +
              `<span>${escapeHtml(version)}${supported}</span><span>${escapeHtml(state)}${percent ? ` ${percent}%` : ""}</span>` +
              `<span class="update-row-msg">${escapeHtml(message)}</span></div>`;
          });
          listEl.innerHTML = rows.length ? rows.join("") : "Chưa có máy học sinh nào kết nối.";
        }
      } catch (err) {
        if (statusEl) statusEl.textContent = `Không đọc được trạng thái cập nhật: ${err.message}`;
      }
    }

    async function startStudentUpdate() {
      if (!liveMode || forceDemoPreview) { addLog("alert", " Demo · dữ liệu giả: không phát cập nhật tới máy thật trong Demo; quay lại Live Server để cập nhật thật."); return; }
      if (updateExamBlocker) {
        renderUpdateExamBlocker(updateExamBlocker);
        addLog("alert", ` Chưa cập nhật được: ca kiểm tra lớp ${updateExamBlocker.class_name || ""} ${updateExamBlocker.state_label || ""}. Thầy bấm Mở đúng ca trong bảng Cập nhật để thu/kết thúc ca trước.`);
        return;
      }
      if (!updatePackageState?.package_ready) { addLog("alert", " Gói cập nhật chưa sẵn sàng, thầy chọn đúng MayTram.exe/ZIP cùng phiên bản rồi kiểm tra lại."); return; }
      const targets = getTargetStations();
      const tq = targetQueryParam(targets);
      if (!tq) { addLog("alert", " Máy đã chọn đang ngoại tuyến hết, chưa cập nhật được."); return; }
      const mode = document.getElementById("update-mode").value;
      const delay = document.getElementById("update-delay").value || "45";
      const modeText = mode === "now" ? "áp dụng ngay khi tải xong (máy tự khởi động lại chương trình học sinh)"
        : mode === "after-lesson" ? `áp dụng sau ${delay} phút` : "áp dụng khi máy khởi động lại";
      const ok = await showConfirmModal({
        title: "Cập nhật máy học sinh",
        message: `Cập nhật ${commandScopeText()} lên phiên bản ${updatePackageState?.package_version || "đã chọn"}, ${modeText}. ` +
          `Nguồn gói: ${updatePackageState?.package_source || updatePackageState?.package_path || "file cạnh máy giáo viên"}. ` +
          `SHA-256: ${String(updatePackageState?.package_sha256 || "").slice(0, 12)}… ` +
          "Phát theo đợt 5 máy, chỉ thay MayTram.exe, giữ nguyên phòng, số máy, khóa thiết bị, cấu hình và mật khẩu gỡ cài đặt. " +
          "Máy còn bản cũ chưa có bộ tự cập nhật sẽ được báo riêng. Không cập nhật khi đang chiếu, thu bài hoặc kiểm tra.",
        confirmText: "Bắt đầu cập nhật",
        cancelText: "Hủy"
      });
      if (!ok) return;
      try {
        const res = await postApi(`/api/update/start?${tq}&mode=${encodeURIComponent(mode)}&delay_minutes=${encodeURIComponent(delay)}`);
        addLog("info", ` Đã bắt đầu cập nhật máy HS (${res.sent ?? 0} máy vào đợt, ${commandScopeText()})`);
        await loadUpdateStatus();
      } catch (err) {
        if (err.examBlocker) renderUpdateExamBlocker(err.examBlocker);
        addLog("alert", ` Không bắt đầu được cập nhật: ${err.message}`);
        await loadUpdateStatus();
      }
    }

    async function studentUpdateAction(action, label) {
      if (!liveMode || forceDemoPreview) {
        addLog("alert", ` Demo · dữ liệu giả: ${label} cập nhật không chạy thật trong Demo.`);
        return;
      }
      try {
        await postApi(`/api/update/${action}`);
        addLog("info", ` ${label} cập nhật máy HS`);
      } catch (err) {
        if (err.examBlocker) renderUpdateExamBlocker(err.examBlocker);
        addLog("alert", ` ${label} cập nhật lỗi: ${err.message}`);
      }
      await loadUpdateStatus();
    }
