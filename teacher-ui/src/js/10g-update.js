    // === CẬP NHẬT MÁY HỌC SINH TỪ MÁY GIÁO VIÊN ===
    let updatePollTimer = null;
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

    async function loadUpdateStatus() {
      const statusEl = document.getElementById("update-status");
      const listEl = document.getElementById("update-machine-list");
      const scopeEl = document.getElementById("update-scope");
      if (scopeEl) scopeEl.textContent = `Phạm vi hiện tại: ${commandScopeText()} (chưa chọn máy = cả phòng)`;
      if (!liveMode || forceDemoPreview) {
        if (statusEl) statusEl.textContent = "Chế độ xem thử: cập nhật chỉ chạy khi kết nối máy giáo viên thật.";
        return;
      }
      try {
        const res = await fetch(`${API_BASE}/api/update/status`, { cache: "no-store", headers: authHeaders() });
        const data = await res.json();
        if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
        if (statusEl) {
          statusEl.textContent = `Máy giáo viên phiên bản ${data.teacher_version}. ${data.package_message}` +
            (data.active ? ` Đang cập nhật lên ${data.version}${data.paused ? " (tạm dừng)" : ""}.` : "");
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
      if (!liveMode || forceDemoPreview) { addLog("alert", " Cập nhật máy HS chỉ chạy ở chế độ thật."); return; }
      const targets = getTargetStations();
      const tq = targetQueryParam(targets);
      if (!tq) { addLog("alert", " Máy đã chọn đang ngoại tuyến hết, chưa cập nhật được."); return; }
      const mode = document.getElementById("update-mode").value;
      const delay = document.getElementById("update-delay").value || "45";
      const modeText = mode === "now" ? "áp dụng ngay khi tải xong (máy tự khởi động lại chương trình học sinh)"
        : mode === "after-lesson" ? `áp dụng sau ${delay} phút` : "áp dụng khi máy khởi động lại";
      const ok = await showConfirmModal({
        title: "Cập nhật máy học sinh",
        message: `Cập nhật ${commandScopeText()} lên phiên bản máy giáo viên, ${modeText}. ` +
          "Phát theo đợt 5 máy, giữ nguyên cấu hình và số máy. Máy còn bản cũ chưa có bộ tự cập nhật sẽ được báo riêng. " +
          "Không cập nhật khi đang chiếu hoặc thu bài.",
        confirmText: "Bắt đầu cập nhật",
        cancelText: "Hủy"
      });
      if (!ok) return;
      try {
        const res = await postApi(`/api/update/start?${tq}&mode=${encodeURIComponent(mode)}&delay_minutes=${encodeURIComponent(delay)}`);
        addLog("info", ` Đã bắt đầu cập nhật máy HS (${res.sent ?? 0} máy vào đợt, ${commandScopeText()})`);
        await loadUpdateStatus();
      } catch (err) {
        addLog("alert", ` Không bắt đầu được cập nhật: ${err.message}`);
        await loadUpdateStatus();
      }
    }

    async function studentUpdateAction(action, label) {
      try {
        await postApi(`/api/update/${action}`);
        addLog("info", ` ${label} cập nhật máy HS`);
      } catch (err) {
        addLog("alert", ` ${label} cập nhật lỗi: ${err.message}`);
      }
      await loadUpdateStatus();
    }
