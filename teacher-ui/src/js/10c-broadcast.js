    // === BROADCAST & EXHIBIT STUDENT (v1.2 Đợt 2C) ===
    let broadcastTab = "teacher";
    let broadcastStatus = {
      active: false,
      kind: "",
      mode: 1,
      monitor_index: 0,
      source_machine_id: "",
      label: "",
      fps: 10,
      target_count: 0,
      compatible_count: 0,
      unsupported_count: 0,
      frames_sent: 0,
      frames_dropped: 0,
    };
    let broadcastBusy = false;

    function setBroadcastStatusText(msg, isError = false) {
      const el = document.getElementById("bc-status-text");
      if (!el) return;
      el.textContent = msg || "";
      el.className = "text-xs font-semibold min-h-[16px] " + (isError ? "text-[#b91c1c]" : "text-[#136c82]");
    }

    function broadcastScopePayload() {
      const selected = typeof selectedUids !== "undefined" && selectedUids.size > 0
        && !(typeof selectAllExplicit !== "undefined" && selectAllExplicit);
      if (!selected) {
        return { targets: "all", label: "cả phòng" };
      }
      const list = stations
        .filter(s => selectedUids.has(s.uid) && s.status !== "offline" && s.machineId)
        .map(s => s.machineId);
      if (!list.length) {
        return { targets: "all", label: "cả phòng" };
      }
      return { targets: list.join(","), label: `${list.length} máy đã chọn` };
    }

    function syncBroadcastScopeText() {
      const el = document.getElementById("bc-scope-text");
      if (!el) return;
      const scope = broadcastScopePayload();
      if (broadcastTab === "student") {
        el.textContent = `Phạm vi nhận: ${scope.label} (tự động loại trừ máy học sinh nguồn đang chiếu).`;
      } else {
        el.textContent = `Phạm vi nhận: ${scope.label}.`;
      }
    }

    function populateBroadcastStudents() {
      const sel = document.getElementById("bc-student-select");
      if (!sel) return;
      const prev = sel.value;
      const online = stations.filter(s => s.status !== "offline" && s.machineId);
      if (!online.length) {
        sel.innerHTML = `<option value="">(Chưa có máy học sinh nào đang kết nối)</option>`;
        return;
      }
      sel.innerHTML = online.map(s => {
        const num = String(s.machine_number || "").trim();
        const label = num ? `Máy ${num} · ${stationDisplayName(s)} (${s.machineId})` : `${s.id || s.machineId} · ${stationDisplayName(s)}`;
        return `<option value="${escapeHtml(s.machineId)}">${escapeHtml(label)}</option>`;
      }).join("");
      const inspected = stations.find(s => s.uid === inspectedUid && s.status !== "offline" && s.machineId);
      if (broadcastStatus.active && broadcastStatus.source_machine_id && online.some(s => s.machineId === broadcastStatus.source_machine_id)) {
        sel.value = broadcastStatus.source_machine_id;
      } else if (inspected) {
        sel.value = inspected.machineId;
      } else if (prev && online.some(s => s.machineId === prev)) {
        sel.value = prev;
      }
    }

    async function loadBroadcastMonitors() {
      const sel = document.getElementById("bc-monitor-select");
      if (!sel) return;
      if (!liveMode || forceDemoPreview) {
        sel.innerHTML = `<option value="0">Màn hình 1 (Chính) · Xem thử Demo</option>`;
        return;
      }
      try {
        const data = await fetchJsonWithTimeout(`${API_BASE}/api/monitors`, 2500);
        const list = Array.isArray(data && data.monitors) ? data.monitors : [];
        if (!list.length) {
          sel.innerHTML = `<option value="0">Màn hình 1 (Chính)</option>`;
          return;
        }
        const prev = Number(sel.value || 0);
        sel.innerHTML = list.map(m =>
          `<option value="${Number(m.index)}">${escapeHtml(m.name || `Màn hình ${Number(m.index) + 1}`)}</option>`
        ).join("");
        if (list.some(m => Number(m.index) === broadcastStatus.monitor_index) && broadcastStatus.active) {
          sel.value = String(broadcastStatus.monitor_index);
        } else if (list.some(m => Number(m.index) === prev)) {
          sel.value = String(prev);
        }
      } catch (err) {
        sel.innerHTML = `<option value="0">Màn hình 1 (Mặc định)</option>`;
      }
    }

    function switchBroadcastTab(kind) {
      broadcastTab = kind === "student" ? "student" : "teacher";
      document.querySelectorAll("[data-bc-tab]").forEach(btn => {
        const active = btn.dataset.bcTab === broadcastTab;
        btn.classList.toggle("active", active);
        btn.setAttribute("aria-selected", active ? "true" : "false");
      });
      const pTeacher = document.getElementById("bc-pane-teacher");
      const pStudent = document.getElementById("bc-pane-student");
      if (pTeacher) pTeacher.classList.toggle("hidden", broadcastTab !== "teacher");
      if (pStudent) pStudent.classList.toggle("hidden", broadcastTab !== "student");
      if (broadcastTab === "student") {
        populateBroadcastStudents();
      } else {
        loadBroadcastMonitors();
      }
      syncBroadcastScopeText();
      setBroadcastStatusText("");
    }

    function openBroadcastModal(kind = "teacher") {
      closeAllPopups("broadcast-modal");
      const modal = document.getElementById("broadcast-modal");
      if (!modal) return;
      modal.classList.remove("hidden");
      switchBroadcastTab(kind);
      applyBroadcastStatus(broadcastStatus);
      if (liveMode && !forceDemoPreview) {
        refreshBroadcastStatus();
      }
    }

    function closeBroadcastModal() {
      const modal = document.getElementById("broadcast-modal");
      if (modal) modal.classList.add("hidden");
    }

    function applyBroadcastStatus(snap) {
      if (!snap || typeof snap !== "object") return;
      broadcastStatus = {
        active: !!snap.active,
        kind: String(snap.kind || ""),
        mode: Number(snap.mode || 1),
        monitor_index: Number(snap.monitor_index || 0),
        source_machine_id: String(snap.source_machine_id || ""),
        label: String(snap.label || ""),
        fps: Number(snap.fps || 10),
        target_count: Number(snap.target_count || 0),
        compatible_count: Number(snap.compatible_count || 0),
        unsupported_count: Number(snap.unsupported_count || 0),
        frames_sent: Number(snap.frames_sent || 0),
        frames_dropped: Number(snap.frames_dropped || 0),
      };

      const isActive = broadcastStatus.active;
      const bar = document.getElementById("broadcast-live-bar");
      const barText = document.getElementById("broadcast-live-text");
      if (bar) bar.classList.toggle("hidden", !isActive);
      if (barText && isActive) {
        const modeTxt = broadcastStatus.mode === 2 ? "Cửa sổ thu phóng" : "Toàn màn hình (Khóa phím/chuột)";
        const counts = `${broadcastStatus.compatible_count}/${broadcastStatus.target_count} máy tương thích`;
        barText.textContent = `Đang chiếu: ${broadcastStatus.label || "Màn hình GV"} · ${modeTxt} · ${counts} · ${broadcastStatus.fps} fps`;
      }

      const btnT = document.getElementById("btn-broadcast-teacher");
      const btnS = document.getElementById("btn-broadcast-student");
      if (btnT) btnT.classList.toggle("active", isActive && broadcastStatus.kind !== "student");
      if (btnS) btnS.classList.toggle("active", isActive && broadcastStatus.kind === "student");

      const modalStop = document.getElementById("bc-btn-stop");
      if (modalStop) modalStop.classList.toggle("hidden", !isActive);

      const mStop = document.getElementById("mobile-bc-stop-btn");
      if (mStop) mStop.classList.toggle("hidden", !isActive);

      const unsup = document.getElementById("bc-unsupported-note");
      if (unsup) {
        if (isActive && broadcastStatus.unsupported_count > 0) {
          unsup.textContent = `Lưu ý: có ${broadcastStatus.unsupported_count} máy đang chạy Agent bản cũ (v1.1) chưa hỗ trợ nhận hình chiếu, hệ thống đã tự động bỏ qua để không gây mất kết nối.`;
          unsup.classList.remove("hidden");
        } else {
          unsup.classList.add("hidden");
        }
      }
    }

    async function refreshBroadcastStatus() {
      if (!liveMode || forceDemoPreview) return;
      try {
        const snap = await fetchJsonWithTimeout(`${API_BASE}/api/broadcast/status`, 2000);
        applyBroadcastStatus(snap);
      } catch (_) {}
    }

    async function startBroadcast() {
      if (broadcastBusy) return;
      if (!liveMode || forceDemoPreview) {
        setBroadcastStatusText("Chế độ xem thử Demo: kết nối QLPM_AI_Server để chiếu thật tới máy học sinh.", true);
        return;
      }
      const modeInput = document.querySelector('input[name="bc-mode"]:checked');
      const mode = modeInput ? modeInput.value : "locked";
      const fpsSel = document.getElementById("bc-fps-select");
      const fps = Number((fpsSel && fpsSel.value) || 10);
      const scope = broadcastScopePayload();

      const payload = {
        kind: broadcastTab,
        mode,
        fps: String(fps),
        targets: scope.targets,
      };
      if (broadcastTab === "teacher") {
        const monSel = document.getElementById("bc-monitor-select");
        payload.monitor = String((monSel && monSel.value) || 0);
      } else {
        const stuSel = document.getElementById("bc-student-select");
        const sourceId = stuSel ? String(stuSel.value || "").trim() : "";
        if (!sourceId) {
          setBroadcastStatusText("Vui lòng chọn 1 máy học sinh đang kết nối để chiếu bài mẫu.", true);
          return;
        }
        payload.source = sourceId;
      }

      broadcastBusy = true;
      const startBtn = document.getElementById("bc-btn-start");
      if (startBtn) startBtn.disabled = true;
      setBroadcastStatusText("Đang khởi chạy phiên chiếu màn hình...");
      try {
        const res = await fetch(`${API_BASE}/api/broadcast/start`, {
          method: "POST",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify(payload),
        });
        if (res.status === 401 && IS_MOBILE_LAN && typeof handleMobileUnauthorized === "function") { handleMobileUnauthorized(); return; }
        const data = await res.json().catch(() => ({}));
        if (!res.ok) {
          setBroadcastStatusText(data.error || `Không bắt đầu chiếu được (HTTP ${res.status}).`, true);
          return;
        }
        applyBroadcastStatus(data);
        addLog("info", `Bắt đầu chiếu: ${data.label || "Màn hình GV"} (${data.compatible_count}/${data.target_count} máy tương thích, ${data.fps} fps)`);
        setBroadcastStatusText(`Đang chiếu tới ${data.compatible_count}/${data.target_count} máy tương thích.`);
        closeBroadcastModal();
      } catch (err) {
        setBroadcastStatusText(`Lỗi kết nối máy chủ: ${err.message}`, true);
      } finally {
        broadcastBusy = false;
        if (startBtn) startBtn.disabled = false;
      }
    }

    async function stopBroadcast() {
      if (broadcastBusy) return;
      if (!liveMode || forceDemoPreview) {
        applyBroadcastStatus({ active: false });
        return;
      }
      broadcastBusy = true;
      try {
        const res = await fetch(`${API_BASE}/api/broadcast/stop`, {
          method: "POST",
          headers: authHeaders(),
        });
        if (res.status === 401 && IS_MOBILE_LAN && typeof handleMobileUnauthorized === "function") { handleMobileUnauthorized(); return; }
        const data = await res.json().catch(() => ({ active: false }));
        applyBroadcastStatus(data);
        addLog("info", "Đã dừng chiếu màn hình");
        setBroadcastStatusText("Đã dừng chiếu.");
      } catch (err) {
        setBroadcastStatusText(`Không dừng chiếu được: ${err.message}`, true);
      } finally {
        broadcastBusy = false;
      }
    }
