    // === LIVE SERVER BRIDGE (QLPM_AI_Server --serve) ===
    let liveBackgroundBroadcast = false;
    let liveBackgroundMobileLan = false;
    function liveBackgroundWarning() {
      const parts = [];
      if (liveBackgroundBroadcast) parts.push("phiên Trình chiếu thật vẫn đang chạy ở nền");
      if (liveBackgroundMobileLan) parts.push("Kết nối Điện thoại LAN thật vẫn đang bật ở nền");
      return parts.length ? ` Cảnh báo: ${parts.join("; ")} — quay lại Live để dừng/tắt.` : "";
    }
    function clearSensitiveDemoInputs() {
      ["room-name-input", "room-code-input", "room-code-confirm-input",
        "teacher-password-input", "teacher-password-confirm-input"].forEach(id => {
        const el = document.getElementById(id);
        if (el) { el.value = ""; if (id !== "room-name-input") el.type = "password"; }
      });
      ["room-code-show", "teacher-password-show"].forEach(id => {
        const el = document.getElementById(id);
        if (el) el.checked = false;
      });
    }
    function refreshPanelsForMode() {
      if (typeof renderRooms === "function") renderRooms();
      if (typeof loadRoomSchedule === "function") loadRoomSchedule();
      if (typeof loadUpdateStatus === "function") loadUpdateStatus();
      if ((!liveMode || forceDemoPreview) && typeof demoPairingGuard === "function") demoPairingGuard("panel Cài máy HS");
      if (typeof refreshMobileLanStatus === "function") refreshMobileLanStatus();
      if (typeof renderLogs === "function") renderLogs();
      if (typeof updateCommunicationPanel === "function") updateCommunicationPanel();
      if (typeof renderRulesPanel === "function") renderRulesPanel();
      if (typeof renderAppsPanel === "function") renderAppsPanel();
      if (typeof loadAttendancePanel === "function") loadAttendancePanel();
      if (typeof syncMobileDrawerUI === "function") syncMobileDrawerUI();
      if (typeof syncBroadcastScopeText === "function") syncBroadcastScopeText();
      if (typeof populateBroadcastStudents === "function") populateBroadcastStudents();
      if (typeof loadBroadcastMonitors === "function") loadBroadcastMonitors();
    }
    function formatLiveDataTime(at = lastLiveDataAt) {
      if (!at) return "--:--";
      const d = at instanceof Date ? at : new Date(at);
      if (Number.isNaN(d.getTime())) return "--:--";
      return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
    }
    function applyDisconnectedCommandLock() {
      document.body.classList.toggle("live-disconnected", !!liveDisconnected);
      const banner = document.getElementById("live-disconnect-banner");
      if (banner) banner.classList.toggle("hidden", !liveDisconnected);
      const text = document.getElementById("live-disconnect-text");
      if (text) text.textContent = `Mất kết nối, dữ liệu lúc ${formatLiveDataTime()}`;
      const selectors = ".commandbar button, .selection-bar button, "
        + ".topbar button:not(#conn-badge), #pc-grid-root button";
      document.querySelectorAll(selectors).forEach(btn => {
        if (liveDisconnected) {
          if (!btn.hasAttribute("data-disconnect-prev-disabled")) {
            btn.setAttribute("data-disconnect-prev-disabled", btn.disabled ? "1" : "0");
          }
          btn.disabled = true;
          btn.setAttribute("aria-disabled", "true");
        } else if (btn.hasAttribute("data-disconnect-prev-disabled")) {
          btn.disabled = btn.getAttribute("data-disconnect-prev-disabled") === "1";
          btn.removeAttribute("data-disconnect-prev-disabled");
          if (!btn.disabled) btn.removeAttribute("aria-disabled");
        }
      });
    }
    function clearLiveDisconnected() {
      if (!liveDisconnected) return;
      liveDisconnected = false;
      applyDisconnectedCommandLock();
    }
    function handleLiveDisconnect() {
      const wasLive = liveMode && !forceDemoPreview;
      if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
      if (wasLive) {
        // Đang Live mất Server LAN: KHÔNG tự chuyển sang Demo. Giữ
        // nguyên lưới/panel/dữ liệu thật gần nhất, làm mờ + băng đỏ +
        // khóa nút lệnh, tự kết nối lại. Demo chỉ mở khi giáo viên
        // tự bấm "Xem thử Demo" trên băng cảnh báo.
        const firstDrop = !liveDisconnected;
        liveDisconnected = true;
        if (!lastLiveDataAt) lastLiveDataAt = new Date();
        closeAllPopups();
        updateConnectionBadge();
        renderGrid();
        applyDisconnectedCommandLock();
        if (firstDrop) {
          addLog("alert", `Mất kết nối Server LAN: giữ lưới máy thật gần nhất (dữ liệu lúc ${formatLiveDataTime()}), các nút lệnh đã khóa; giao diện tự kết nối lại mỗi 3 giây. Demo chỉ mở khi thầy tự chọn.`);
        }
      } else {
        liveMode = false;
        serverInfo = null;
        if (typeof resetBroadcastStatusInactive === "function") resetBroadcastStatusInactive();
        updateConnectionBadge();
        syncRowControls();
        renderGrid();
      }
      scheduleReconnect();
    }
    function inferAppType(appName) {
      const low = String(appName || "").toLowerCase();
      if (low.includes("desktop") || low.includes("sạch")) return "clean_desktop";
      if (low.includes("chrome") || low.includes("edge") || low.includes("cốc cốc") || low.includes("coccoc") || low.includes("firefox")) return "browser";
      if (low.includes("python") || low.includes("idle") || low.includes("code")) return "python";
      if (low.includes("word") || low.includes("notepad") || low.includes("paint")) return "word";
      if (low.includes("excel")) return "excel";
      if (low.includes("powerpnt") || low.includes("powerpoint")) return "ppt";
      if (low.includes("scratch")) return "scratch";
      return "word";
    }

    function updateConnectionBadge() {
      const badge = document.getElementById("conn-badge");
      const sub = document.getElementById("header-subtitle");
      const detail = document.getElementById("server-detail-text");
      if (liveMode && !forceDemoPreview && liveDisconnected) {
        const room = (serverInfo && serverInfo.room_name) || "Phòng Tin học";
        badge.className = "pill-btn";
        badge.innerHTML = '<span class="live-dot off"></span>Mất kết nối';
        badge.title = `Mất kết nối Server LAN. Đang giữ lưới máy thật gần nhất, dữ liệu lúc ${formatLiveDataTime()}; các nút lệnh đã khóa. Bấm để kết nối lại ngay.`;
        sub.textContent = room;
        sub.title = room;
        if (detail) detail.textContent = `Mất kết nối, dữ liệu lúc ${formatLiveDataTime()} · Phòng ${room} · Giao diện tự kết nối lại mỗi 3 giây; Demo chỉ mở khi thầy tự chọn.`;
      } else if (liveMode && !forceDemoPreview && serverInfo) {
        const room = serverInfo.room_name || "Phòng Tin học";
        badge.className = "pill-btn";
        badge.innerHTML = '<span class="live-dot"></span>Live';
        badge.title = "Đã kết nối trực tiếp tới Server LAN (đã xác thực). Bấm để kiểm tra lại.";
        sub.textContent = room;
        sub.title = room;
        if (detail) detail.textContent = `${serverInfo.name} ${serverInfo.version} · Phòng ${room} · Cổng điều khiển TCP ${serverInfo.tcp_port} · Đã xác thực`;
      } else if (liveMode && forceDemoPreview && serverInfo) {
        badge.className = "pill-btn";
        badge.innerHTML = `<span class="live-dot off"></span>Xem thử Demo · ${stations.length} máy mẫu`;
        badge.title = "Demo dùng cùng giao diện thật, chỉ khác dữ liệu giả (40 máy mẫu, 4 dãy); lệnh chỉ mô phỏng, không gửi tới máy thật. Bấm để quay lại Live Server.";
        sub.textContent = "Phòng Tin học mẫu (Demo)";
        sub.title = "Demo: cùng giao diện thật, chỉ khác dữ liệu giả; lệnh chỉ mô phỏng";
        if (detail) detail.textContent = `Demo · dữ liệu giả · Phòng Tin học mẫu · ${stations.length} máy mẫu (server thật đang chạy ở nền, lệnh Demo không gửi máy thật).${liveBackgroundWarning()}`;
      } else {
        badge.className = "pill-btn";
        badge.innerHTML = `<span class="live-dot off"></span>Demo · ${stations.length} máy mẫu`;
        badge.title = "Chưa tìm thấy Server LAN, đang xem Demo 40 máy mẫu: cùng giao diện thật, chỉ khác dữ liệu giả, lệnh chỉ mô phỏng. Bấm để kết nối lại.";
        sub.textContent = "Phòng Tin học mẫu (Demo)";
        sub.title = "Chưa kết nối Server LAN — Demo dùng cùng giao diện thật, chỉ khác dữ liệu giả";
        if (detail) detail.textContent = "Demo · dữ liệu giả · Phòng Tin học mẫu · 40 máy mẫu. Mở QLPM_AI_Server trên máy giáo viên để giám sát trực tiếp.";
        // No live server: firewall state is unknown again (neutral chip,
        // no warning log) and a later non-ok state should warn afresh.
        updateFirewallBadge(null, "", { neutral: true });
      }
      const gridLabel = document.getElementById("grid-mode-label-text");
      const gridLabelWrap = document.getElementById("grid-mode-label");
      const demo = !liveMode || forceDemoPreview;
      if (gridLabel) gridLabel.textContent = demo ? "Lưới máy mẫu · Demo"
        : liveDisconnected ? `Lưới trực tiếp · dữ liệu lúc ${formatLiveDataTime()}` : "Lưới trực tiếp";
      if (gridLabelWrap) gridLabelWrap.title = demo
        ? "Demo · dữ liệu giả: lưới 40 máy mẫu, cùng giao diện thật"
        : liveDisconnected
          ? `Mất kết nối: lưới máy thật gần nhất, dữ liệu lúc ${formatLiveDataTime()}; nút lệnh đã khóa`
          : "Lưới màn hình trực tiếp của cả phòng";
    }

    async function fetchJsonWithTimeout(url, timeoutMs = 2000) {
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), timeoutMs);
      try {
        const res = await fetch(url, { cache: "no-store", signal: ctrl.signal, headers: authHeaders() });
        if (res.status === 401 && IS_MOBILE_LAN && typeof handleMobileUnauthorized === "function") {
          handleMobileUnauthorized();
        }
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return await res.json();
      } finally {
        clearTimeout(timer);
      }
    }

    function scheduleReconnect() {
      if (reconnectTimer) return;
      reconnectTimer = setInterval(() => { probeServerConnection(false); }, 3000);
    }
    function stopReconnect() {
      if (reconnectTimer) { clearInterval(reconnectTimer); reconnectTimer = null; }
    }

    async function copyRoomSecret() {
      const demo = !liveMode || forceDemoPreview;
      const room = demo ? "Phòng Tin học mẫu (Demo)"
        : ((serverInfo && serverInfo.room_name) || "Phòng Tin học");
      await showNoticeModal({
        title: demo ? "Demo · dữ liệu giả — Thông tin phòng mẫu" : "Thông tin phòng máy",
        message: `${demo ? "Demo · dữ liệu giả: không hiện tên phòng/mã phòng thật.\n\n" : ""}Tên phòng đang dùng: ${room}\n\nMã phòng là mã do thầy tự đặt cho phòng này (không hiện lại vì bảo mật). Khi cài máy học sinh: nhấp đúp CaiDat_QLPM_AI.exe, chọn đúng tên phòng "${room}" trong danh sách quét phòng, rồi nhập mã phòng đó.\n\nThầy dạy nhiều phòng: bấm nút "Hồ sơ phòng" ở trên, tạo hồ sơ cho từng phòng rồi bấm tên phòng để chuyển, không cần khởi động lại.`,
      });
      addLog("info", `${demo ? "[Demo] " : ""}Phòng hiện tại: ${room} — máy học sinh chọn đúng tên phòng rồi nhập mã phòng do thầy đặt`);
    }


    // === MULTI-ROOM PROFILES ===
    // Click a room name to switch the running server to that lab without
    // restarting. The API returns id/name/active only; the room code is
    // typed here, sent once over the token-authenticated local API, and
    // never shown again.
    let roomsState = [];
    // activeRoomId is declared with liveMeta (used by layout storage).
    let editingRoomId = null;
    let roomsBusy = false;

    function setRoomsStatus(text, isError = false) {
      const el = document.getElementById("rooms-status");
      if (!el) return;
      el.textContent = text || "";
      el.classList.toggle("rooms-error", !!isError);
    }

    function toggleRoomsPanel() {
      const panel = document.getElementById("rooms-panel");
      if (!panel) return;
      const willOpen = panel.classList.contains("hidden");
      if (willOpen) closeAllPopups("rooms-panel");
      panel.classList.toggle("hidden", !willOpen);
      if (willOpen) loadRooms();
    }

    function toggleRoomCodeVisibility(checkbox) {
      const type = checkbox.checked ? "text" : "password";
      document.getElementById("room-code-input").type = type;
      document.getElementById("room-code-confirm-input").type = type;
    }

    async function roomsRequest(path, body = null) {
      const opts = { cache: "no-store", headers: authHeaders() };
      if (body !== null) {
        opts.method = "POST";
        opts.headers = authHeaders({ "Content-Type": "application/json" });
        opts.body = JSON.stringify(body);
      }
      const res = await fetch(`${API_BASE}${path}`, opts);
      if (res.status === 401 && IS_MOBILE_LAN && typeof handleMobileUnauthorized === "function") {
        handleMobileUnauthorized();
      }
      let data = {};
      try { data = await res.json(); } catch (e) { data = { ok: false, error: `HTTP ${res.status}` }; }
      if (!res.ok || data.ok === false) {
        const err = new Error(data.error || `HTTP ${res.status}`);
        err.status = res.status;
        // Ca kiểm tra chặn lệnh (409): giữ nguyên dữ liệu ca để giao
        // diện hiện nút mở đúng ca thay vì chỉ báo lỗi chung.
        err.examBlocker = data.exam_blocker || null;
        err.skippedMachineIds = Array.isArray(data.skipped_machine_ids)
          ? data.skipped_machine_ids : [];
        if (err.examBlocker && typeof refreshExamGuard === "function") refreshExamGuard();
        throw err;
      }
      // Lệnh cả phòng bỏ qua máy thuộc ca: báo rõ máy bị bỏ qua, không
      // để thầy tưởng đã gửi đủ cả phòng.
      if (Number(data.skipped_exam || 0) > 0 && data.message) {
        addLog("alert", ` ${data.message}`);
      }
      if (data.exam_blocker && typeof refreshExamGuard === "function") refreshExamGuard();
      return data;
    }

    // Wipe every piece of state that belongs to the previous room and
    // load the new room's own layout. Without this, the old room's
    // rows/machine numbers (liveMeta), selection, thumbnails and open
    // modals leaked into the new room and commands could target
    // machines that are not in it.
    function resetRoomScopedState(newRoomId) {
      roomSwitchEpoch += 1;
      if (layoutSaveTimer) { clearTimeout(layoutSaveTimer); layoutSaveTimer = null; }
      // Modals first: remote HD must stop without notifying the (new
      // room's) server about the old room's machine.
      closeRemoteModal(true);
      closeLaunchFleetModal();
      // Turn edit mode off directly: closeAllPopups would save the
      // outgoing room's layout, but activeRoomId already points at the
      // new room, so that save would land under the wrong key/server.
      if (editLayoutMode) {
        editLayoutMode = false;
        setBtnLabel(document.getElementById("btn-edit-layout"),
          "layout", "Sắp xếp dãy & số máy");
      }
      closeAllPopups("rooms-panel");
      hideHoverPreview();
      loadLiveMetaForRoom(newRoomId);
      rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
      stations = [];
      selectedUids.clear();
      selectAllExplicit = false;
      inspectedUid = "";
      inspectedId = "";
      lastClickedUid = "";
      editingNumberUid = "";
      Object.keys(machineNumberDrafts).forEach(uid => delete machineNumberDrafts[uid]);
      draggedUid = null;
      if (typeof ThumbQueue !== "undefined" && ThumbQueue.abortAll) ThumbQueue.abortAll();
      thumbCache.forEach(entry => {
        if (entry && entry.url) URL.revokeObjectURL(entry.url);
      });
      thumbCache.clear();
      lastGridHtml = "";
      if (typeof lastGridStructureKey !== "undefined") lastGridStructureKey = "";
      if (typeof lastInspectorSig !== "undefined") lastInspectorSig = "";
      seenAckKeys.clear();
      seenViolationKeys.clear();
      seenConnEventIds.clear();
      seenUsbErrorKeys.clear();
      lastCollectResult = null;
      const collectBox = document.getElementById("collect-result");
      if (collectBox) collectBox.className = "collect-result";
      // Exam collect deletes student work after collecting; it must
      // never silently carry over into another room.
      if (examCollect) {
        examCollect = false;
        updateFilesPanel();
      }
      classroomRulesKnown = false;
      // Class log is per room on the server: drop the previous room's
      // lines and reload the new room's, otherwise the panel kept
      // showing (and classLogLoaded blocked reloading) the old room.
      classLogLoaded = false;
      classLogLoading = false;
      logs.length = 0;
      renderLogs();
      lastGridHtml = null;
      syncRowControls();
      renderGrid();
      updateSelectionUI();
      loadClassLog();
      // Server-side layout for the new room, then a fresh poll. The
      // epoch guards inside both drop stale results if the teacher
      // switches again before they land.
      loadServerLayout().then(() => {
        rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
        syncRowControls();
        renderGrid();
      });
    }

    function applyRoomsData(data) {
      roomsState = Array.isArray(data.rooms) ? data.rooms : [];
      const previousRoomId = activeRoomId;
      const newRoomId = data.active_id || null;
      if (previousRoomId === null && newRoomId) {
        // First time the active room becomes known: the in-memory
        // layout (legacy key + server layout) belongs to this room.
        // Migrate it to the room's own key — unless that key already
        // has a layout, which then wins over the legacy copy — and
        // drop the legacy key so it cannot leak into another room or
        // resurrect after a reset.
        activeRoomId = newRoomId;
        try {
          if (localStorage.getItem(liveLayoutKey(newRoomId))) {
            loadLiveMetaForRoom(newRoomId);
            rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
            syncRowControls();
            loadServerLayout().then(() => {
              rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
              syncRowControls();
              renderGrid();
              pollLiveServer();
            });
          } else {
            localStorage.setItem(liveLayoutKey(newRoomId), JSON.stringify(liveMeta));
          }
          localStorage.removeItem(LIVE_LAYOUT_KEY);
        } catch (e) {}
      } else if (newRoomId !== previousRoomId) {
        // Persist the outgoing room's layout under its own key before
        // wiping, so switching back restores it exactly.
        try {
          if (previousRoomId) {
            localStorage.setItem(liveLayoutKey(previousRoomId), JSON.stringify(liveMeta));
          }
        } catch (e) {}
        activeRoomId = newRoomId;
        resetRoomScopedState(newRoomId);
      }
      const active = roomsState.find(r => r.active);
      if (active && serverInfo) {
        serverInfo.room_name = active.name;
        updateConnectionBadge();
      }
      renderRooms();
      if (typeof syncMobileDrawerUI === "function") syncMobileDrawerUI();
    }

    async function loadRooms() {
      if (!liveMode || forceDemoPreview) {
        setRoomsStatus("Demo · dữ liệu giả: hồ sơ phòng mẫu bên dưới chỉ để xem giao diện, không chuyển/sửa/xóa phòng thật. Quay lại Live Server để thao tác phòng thật.", true);
        renderRooms();
        return;
      }
      try {
        applyRoomsData(await roomsRequest("/api/rooms"));
      } catch (err) {
        setRoomsStatus(String(err && err.message ? err.message : err), true);
      }
    }

    function renderRooms() {
      const list = document.getElementById("rooms-list");
      if (!list) return;
      const demo = !liveMode || forceDemoPreview;
      ["room-name-input", "room-code-input", "room-code-confirm-input", "room-code-show", "btn-room-save", "btn-room-cancel-edit"].forEach(id => {
        const el = document.getElementById(id);
        if (el) {
          el.disabled = demo;
          if (demo) el.title = "Demo · dữ liệu giả: biểu mẫu phòng mẫu bị khóa, không tạo/sửa phòng thật";
        }
      });
      list.textContent = "";
      if (!liveMode || forceDemoPreview) {
        // Cùng panel/nút như thật nhưng dữ liệu phòng là mẫu và mọi nút
        // đều khóa: không lộ tên phòng thật, không chạm phòng thật.
        [["Phòng Tin học mẫu (Demo)", true], ["Phòng Tin học 2 mẫu (Demo)", false]].forEach(([name, active]) => {
          const chip = document.createElement("span");
          chip.className = "room-chip" + (active ? " room-active" : "");
          const selectBtn = document.createElement("button");
          selectBtn.className = "room-select";
          selectBtn.textContent = name;
          selectBtn.disabled = true;
          selectBtn.title = "Demo · dữ liệu giả: không chuyển phòng thật trong Demo";
          chip.appendChild(selectBtn);
          if (active) {
            const badge = document.createElement("span");
            badge.className = "room-badge";
            badge.textContent = "Đang xem mẫu";
            chip.appendChild(badge);
          }
          ["Sửa", "Xóa"].forEach(label => {
            const btn = document.createElement("button");
            btn.className = "room-tool" + (label === "Xóa" ? " room-delete" : "");
            btn.textContent = label;
            btn.disabled = true;
            btn.title = "Demo · dữ liệu giả: không sửa/xóa phòng thật trong Demo";
            chip.appendChild(btn);
          });
          list.appendChild(chip);
        });
        setRoomsStatus("Demo · dữ liệu giả: hai phòng mẫu, biểu mẫu bị khóa; không chuyển/tạo/sửa/xóa phòng thật.", true);
        return;
      }
      if (!roomsState.length) {
        const span = document.createElement("span");
        span.textContent = "Chưa có hồ sơ phòng nào.";
        list.appendChild(span);
        return;
      }
      roomsState.forEach(room => {
        const chip = document.createElement("span");
        chip.className = "room-chip" + (room.active ? " room-active" : "");
        const selectBtn = document.createElement("button");
        selectBtn.className = "room-select";
        selectBtn.textContent = room.name;
        selectBtn.title = room.active
          ? "Phòng đang dùng"
          : `Bấm để chuyển sang phòng "${room.name}" (không cần khởi động lại)`;
        selectBtn.onclick = () => selectRoomProfile(room);
        chip.appendChild(selectBtn);
        if (room.active) {
          const badge = document.createElement("span");
          badge.className = "room-badge";
          badge.textContent = "Đang dùng";
          chip.appendChild(badge);
        }
        const editBtn = document.createElement("button");
        editBtn.className = "room-tool";
        editBtn.textContent = "Sửa";
        editBtn.title = `Sửa tên/mã của hồ sơ phòng "${room.name}"`;
        editBtn.onclick = () => startRoomEdit(room);
        chip.appendChild(editBtn);
        const deleteBtn = document.createElement("button");
        deleteBtn.className = "room-tool room-delete";
        deleteBtn.textContent = "Xóa";
        deleteBtn.title = `Xóa hồ sơ phòng "${room.name}" khỏi danh sách`;
        deleteBtn.onclick = () => deleteRoomProfile(room);
        chip.appendChild(deleteBtn);
        list.appendChild(chip);
      });
    }

    async function selectRoomProfile(room) {
      if (!liveMode || forceDemoPreview) {
        setRoomsStatus("Demo · dữ liệu giả: không chuyển phòng thật trong Demo. Thầy quay lại Live Server rồi chuyển phòng.", true);
        return;
      }
      if (roomsBusy || room.active) return;
      const current = roomsState.find(r => r.active);
      const switchNote = `Máy học sinh của phòng hiện tại${current ? ` "${current.name}"` : ""} sẽ ngắt kết nối. `
        + `Máy học sinh của phòng "${room.name}" (đã cài đúng tên phòng + mã phòng này) sẽ tự dò và kết nối, không cần khởi động lại chương trình.`;
      // Còn khóa tạm thời/khóa mặc định đang mở tạm thời thì nhắc
      // trước với đủ lựa chọn mở rồi chuyển / giữ nguyên / ở lại;
      // không còn gì thì hỏi xác nhận chuyển phòng như cũ.
      const leave = typeof confirmLeaveRoomWithLocks === "function"
        ? await confirmLeaveRoomWithLocks({
            title: `Chuyển sang phòng "${room.name}"`,
            verb: "chuyển phòng",
            extraMessage: switchNote,
          })
        : "none";
      if (leave === "stay") return;
      if (leave === "none") {
        const ok = await showConfirmModal({
          title: `Chuyển sang phòng "${room.name}"`,
          message: `Chuyển sang phòng "${room.name}" ngay bây giờ?\n\n${switchNote}`,
          confirmText: "Chuyển phòng",
        });
        if (!ok) return;
      }
      roomsBusy = true;
      setRoomsStatus(`Đang chuyển sang phòng "${room.name}"…`);
      try {
        const data = await roomsRequest(`/api/rooms/${encodeURIComponent(room.id)}/select`, {});
        applyRoomsData(data);
        setRoomsStatus(data.message || `Đã chuyển sang phòng "${room.name}".`);
        addLog("info", ` Đã chuyển sang phòng "${room.name}" (không cần khởi động lại)`);
        pollLiveServer(true);
      } catch (err) {
        setRoomsStatus(String(err && err.message ? err.message : err), true);
      } finally {
        roomsBusy = false;
      }
    }

    function startRoomEdit(room) {
      if (!liveMode || forceDemoPreview) {
        setRoomsStatus("Demo · dữ liệu giả: không sửa hồ sơ phòng thật trong Demo.", true);
        return;
      }
      editingRoomId = room.id;
      document.getElementById("room-name-input").value = room.name;
      document.getElementById("room-code-input").value = "";
      document.getElementById("room-code-confirm-input").value = "";
      document.getElementById("room-code-label").textContent =
"Mã phòng mới (để trống nếu giữ mã cũ và không đổi tên; đổi tên thì nhập lại mã)";
      setBtnLabel(document.getElementById("btn-room-save"), "save", "Lưu sửa phòng");
      document.getElementById("btn-room-cancel-edit").classList.remove("hidden");
      setRoomsStatus(`Đang sửa phòng "${room.name}". Mã phòng cũ không hiện lại; để trống ô mã nếu giữ nguyên mã và tên.`);
      document.getElementById("room-name-input").focus();
    }

    function cancelRoomEdit() {
      editingRoomId = null;
      document.getElementById("room-name-input").value = "";
      document.getElementById("room-code-input").value = "";
      document.getElementById("room-code-confirm-input").value = "";
      document.getElementById("room-code-label").textContent =
"Mã phòng (đúng 4 ký tự chữ/số)";
      setBtnLabel(document.getElementById("btn-room-save"), "plus", "Tạo phòng");
      document.getElementById("btn-room-cancel-edit").classList.add("hidden");
      setRoomsStatus((!liveMode || forceDemoPreview)
        ? "Demo · dữ liệu giả: biểu mẫu phòng mẫu bị khóa." : "");
    }

    async function saveRoomProfile() {
      if (roomsBusy) return;
      if (!liveMode || forceDemoPreview) {
        setRoomsStatus("Demo · dữ liệu giả: không lưu hồ sơ phòng thật trong Demo. Thầy quay lại Live Server rồi lưu.", true);
        return;
      }
      const name = document.getElementById("room-name-input").value.trim();
      const code = document.getElementById("room-code-input").value;
      const confirmCode = document.getElementById("room-code-confirm-input").value;
      if (!name) {
        setRoomsStatus("Thầy nhập Tên phòng giúp em, ví dụ: Phòng Tin học 2.", true);
        return;
      }
      if (name.includes("|")) {
        setRoomsStatus("Tên phòng không được chứa ký tự '|'.", true);
        return;
      }
      const editing = editingRoomId
        ? roomsState.find(r => r.id === editingRoomId)
        : null;
      if (!editing && !code) {
        setRoomsStatus("Thầy nhập mã phòng 4 ký tự cho phòng mới giúp em (ví dụ: A1B2).", true);
        return;
      }
      if (editing && name !== editing.name && !code) {
        setRoomsStatus("Đổi tên phòng cần nhập lại mã phòng (kèm xác nhận) vì khóa phòng gắn với tên phòng.", true);
        return;
      }
      if (code) {
        if (!/^[A-Za-z0-9]{4}$/.test(code)) {
          setRoomsStatus("Mã phòng gồm đúng 4 ký tự chữ hoặc số, không khoảng trắng (ví dụ: A1B2).", true);
          return;
        }
        if (code !== confirmCode) {
          setRoomsStatus("Hai ô mã phòng chưa giống nhau. Thầy nhập lại cho khớp giúp em.", true);
          return;
        }
      }
      // Sửa tên/mã phòng đang dùng sẽ ngắt máy của phòng cũ như
      // chuyển phòng: nhắc khóa trước, không chặn cứng.
      if (editing && editing.active && (name !== editing.name || code)
          && typeof confirmLeaveRoomWithLocks === "function") {
        const leave = await confirmLeaveRoomWithLocks({
          title: `Sửa phòng đang dùng "${editing.name}"`,
          verb: "lưu sửa phòng",
          stayText: "Chưa lưu, ở lại phòng này",
          extraMessage: "Lưu sửa tên/mã phòng đang dùng sẽ áp dụng ngay và máy học sinh của phòng cũ sẽ ngắt; các máy cần chọn đúng tên phòng mới và nhập mã phòng mới nếu thầy vừa đổi mã.",
        });
        if (leave === "stay") return;
      }
      roomsBusy = true;
      const saveBtn = document.getElementById("btn-room-save");
      saveBtn.disabled = true;
      setRoomsStatus(editing ? "Đang lưu sửa phòng…" : "Đang tạo phòng…");
      try {
        const data = editing
          ? await roomsRequest(`/api/rooms/${encodeURIComponent(editing.id)}/edit`, { name, code })
          : await roomsRequest("/api/rooms", { name, code });
        applyRoomsData(data);
        setRoomsStatus(data.message || "Đã lưu hồ sơ phòng.");
        addLog("info", ` ${data.message || "Đã lưu hồ sơ phòng"}`);
        cancelRoomEdit();
        setRoomsStatus(data.message || "Đã lưu hồ sơ phòng.");
        pollLiveServer();
      } catch (err) {
        setRoomsStatus(String(err && err.message ? err.message : err), true);
      } finally {
        roomsBusy = false;
        saveBtn.disabled = false;
      }
    }

    async function deleteRoomProfile(room) {
      if (!liveMode || forceDemoPreview) {
        setRoomsStatus("Demo · dữ liệu giả: không xóa hồ sơ phòng thật trong Demo.", true);
        return;
      }
      if (roomsBusy) return;
      // Xóa phòng đang dùng = rời phòng này sang phòng còn lại: nhắc
      // khóa trước như chuyển phòng (lựa chọn trong hộp nhắc đã gồm
      // đồng ý xóa, không hỏi hai lần).
      if (room.active && typeof confirmLeaveRoomWithLocks === "function") {
        const leave = await confirmLeaveRoomWithLocks({
          title: `Xóa hồ sơ phòng "${room.name}"`,
          verb: "xóa phòng",
          extraMessage: "Đây là phòng đang dùng: chương trình sẽ chuyển sang phòng còn lại, máy học sinh của phòng này sẽ ngắt và không kết nối được nữa cho đến khi thầy tạo lại đúng tên phòng + mã phòng.",
        });
        if (leave === "stay") return;
        if (leave !== "none") {
          // Đã chọn mở/giữ nguyên và xóa trong hộp nhắc khóa.
          roomsBusy = true;
          try {
            const data = await roomsRequest(
              `/api/rooms/${encodeURIComponent(room.id)}/delete`,
              { confirm: true }
            );
            if (editingRoomId === room.id) cancelRoomEdit();
            applyRoomsData(data);
            setRoomsStatus(data.message || `Đã xóa phòng "${room.name}".`);
            addLog("info", ` ${data.message || `Đã xóa phòng "${room.name}"`}`);
            pollLiveServer(true);
          } catch (err) {
            setRoomsStatus(String(err && err.message ? err.message : err), true);
          } finally {
            roomsBusy = false;
          }
          return;
        }
      }
      const ok = await showConfirmModal({
        title: `Xóa hồ sơ phòng "${room.name}"`,
        message: `Xóa hồ sơ phòng "${room.name}"?\n\n` +
          (room.active
            ? "Đây là phòng đang dùng: chương trình sẽ chuyển sang phòng còn lại và máy học sinh của phòng này sẽ ngắt.\n"
            : "") +
          "Máy học sinh đã cài theo phòng này sẽ không kết nối được nữa cho đến khi thầy tạo lại đúng tên phòng + mã phòng. Thầy chắc chắn muốn xóa không?",
        confirmText: "Xóa phòng",
        danger: true,
      });
      if (!ok) return;
      roomsBusy = true;
      try {
        const data = await roomsRequest(
`/api/rooms/${encodeURIComponent(room.id)}/delete`,
          { confirm: true }
        );
        if (editingRoomId === room.id) cancelRoomEdit();
        applyRoomsData(data);
        setRoomsStatus(data.message || `Đã xóa phòng "${room.name}".`);
        addLog("info", ` ${data.message || `Đã xóa phòng "${room.name}"`}`);
        pollLiveServer(true);
      } catch (err) {
        setRoomsStatus(String(err && err.message ? err.message : err), true);
      } finally {
        roomsBusy = false;
      }
    }

    // === FIREWALL / CONTROL-PORT STATUS ===
    // GET /api/info reports firewall_state ("ok" | "missing" | "blocked" |
    // "unknown") + firewall_message; POST /api/action/firewall-repair
    // returns the same pair after trying to (re)create the Windows
    // Firewall rule for the control port (TCP 45450). Without that rule a
    // student PC can discover the room yet time out connecting, and the
    // teacher PC never shows a firewall prompt.
    function updateFirewallBadge(state, message, options = {}) {
      const chip = document.getElementById("firewall-badge");
      const repairBtn = document.getElementById("btn-firewall-repair");
      const port = (serverInfo && serverInfo.tcp_port) || 45450;
      const normalized = String(state || "").toLowerCase();

      if (options.neutral || (!normalized && options.neutral !== false && !message && !liveMode)) {
        currentFirewallState = null;
        currentFirewallMessage = "";
        firewallWarnedKey = null;
        if (chip) {
          const demo = !liveMode || forceDemoPreview;
          chip.className = demo ? "fw-chip fw-ok pill-btn" : "fw-chip fw-unchecked pill-btn";
          chip.innerHTML = icon("shield") + (demo ? "Tường lửa: đã mở (Demo)" : "Tường lửa: chưa kiểm tra");
          chip.title = demo
            ? "Demo · dữ liệu giả: trạng thái tường lửa mẫu; không kiểm tra/sửa tường lửa thật trong Demo"
            : "Trạng thái tường lửa / cổng điều khiển sẽ hiện sau khi kết nối Live Server";
        }
        if (repairBtn) repairBtn.classList.remove("fw-repair-attention");
        return;
      }

      const known = ["ok", "missing", "blocked", "unknown"].includes(normalized) ? normalized : "unknown";
      const defaults = {
        ok: `Tường lửa đã mở cổng điều khiển TCP ${port} cho máy học sinh kết nối.`,
        missing: `Chưa có quy tắc tường lửa mở cổng điều khiển TCP ${port} — máy học sinh dò thấy phòng nhưng kết nối có thể bị hết thời gian chờ.`,
        blocked: `Tường lửa đang chặn cổng điều khiển TCP ${port} — máy học sinh không kết nối được tới máy giáo viên.`,
        unknown: `Chưa xác định được trạng thái tường lửa cho cổng điều khiển TCP ${port}.`
      };
      const labels = {
        ok: "Tường lửa: đã mở",
        missing: "Tường lửa: chưa mở cổng",
        blocked: "Tường lửa: bị chặn",
        unknown: "Tường lửa: chưa rõ"
      };
      const msg = String(message || "").trim() || defaults[known];
      currentFirewallState = known;
      currentFirewallMessage = msg;

      if (chip) {
        chip.className = `fw-chip fw-${known} pill-btn`;
        chip.title = msg;
        chip.innerHTML = icon(known === "ok" ? "shield" : "shield-alert") + escapeHtml(labels[known]);
      }
      if (repairBtn) repairBtn.classList.toggle("fw-repair-attention", known !== "ok");

      if (known === "ok") {
        firewallWarnedKey = null;
      } else if (options.warn !== false) {
        // Warn in the class log once per distinct problem, not on every probe.
        const key = `${known}|${msg}`;
        if (key !== firewallWarnedKey) {
          firewallWarnedKey = key;
          addLog("alert", `Tường lửa chưa mở cổng TCP ${port}: ${msg} Bấm Cài đặt > Sửa tường lửa (Yes nếu Windows hỏi UAC).`);
        }
      }
    }

    function setFirewallRepairButtonsBusy(busy) {
      const headerBtn = document.getElementById("btn-firewall-repair");
      if (headerBtn) {
        headerBtn.disabled = busy;
        setBtnLabel(headerBtn, busy ? "refresh" : "shield", busy ? "Đang sửa tường lửa…" : "Sửa tường lửa");
      }
      document.querySelectorAll('[data-action="firewall-repair"]').forEach(btn => {
        btn.disabled = busy;
        setBtnLabel(btn, busy ? "refresh" : "shield", busy ? "Đang sửa tường lửa…" : "Sửa tường lửa");
      });
    }

    async function repairFirewall() {
      if (firewallRepairInFlight) return;
      if (!liveMode || forceDemoPreview) {
        const text = forceDemoPreview
          ? "Đang xem thử giao diện Demo nên chưa sửa được tường lửa — thầy bấm huy hiệu Demo ở header để quay lại Live Server, rồi bấm lại nút \" Sửa tường lửa\"."
          : "Chưa kết nối Live Server nên chưa sửa được tường lửa — hãy mở QLPM_AI_Server trên máy giáo viên, chờ huy hiệu Live Server hiện lên rồi bấm lại nút \" Sửa tường lửa\".";
        addLog("alert", text);
        await showNoticeModal({ title: "Chưa sửa được tường lửa", message: text });
        return;
      }
      firewallRepairInFlight = true;
      setFirewallRepairButtonsBusy(true);
      addLog("info", " Đang sửa tường lửa để mở cổng điều khiển cho máy học sinh — nếu Windows hiện hộp thoại quyền (UAC), thầy bấm Yes; việc này có thể mất tới khoảng 30 giây.");
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), 65000);
      try {
        const res = await fetch(`${API_BASE}/api/action/firewall-repair`, {
          method: "POST",
          cache: "no-store",
          headers: authHeaders(),
          signal: ctrl.signal
        });
        let data = {};
        try {
          data = await res.json();
        } catch (e) {
          data = {};
        }
        const message = String(data.message || data.error || "").trim()
          || (res.ok && data.ok !== false
            ? "Đã sửa tường lửa xong."
            : `Sửa tường lửa chưa thành công (HTTP ${res.status}).`);
        if (data.firewall_state || data.firewall_message) {
          if (serverInfo) {
            if (data.firewall_state) serverInfo.firewall_state = data.firewall_state;
            if (data.firewall_message) serverInfo.firewall_message = data.firewall_message;
          }
          // The result message below is the log entry for this attempt, so
          // do not let the badge update add a second warning for it.
          updateFirewallBadge(data.firewall_state, data.firewall_message || message, { warn: false });
          if (currentFirewallState && currentFirewallState !== "ok") {
            firewallWarnedKey = `${currentFirewallState}|${currentFirewallMessage}`;
          }
        }
        const succeeded = res.ok && data.ok !== false;
        addLog(succeeded ? "info" : "alert", ` ${message}`);
        await showNoticeModal({ title: succeeded ? "Đã sửa tường lửa" : "Sửa tường lửa chưa xong", message });
        if (succeeded) {
          // Refresh the grid right away so newly connecting students show up.
          pollLiveServer();
        }
      } catch (err) {
        const message = err && err.name === "AbortError"
          ? "Sửa tường lửa quá lâu chưa xong (có thể hộp thoại quyền UAC đang chờ thầy bấm Yes, hoặc Windows chưa phản hồi). Thầy kiểm tra hộp thoại UAC trên màn hình, rồi bấm lại nút \" Sửa tường lửa\" nếu cần."
          : `Sửa tường lửa thất bại: ${err && err.message ? err.message : err}. Thầy kiểm tra QLPM_AI_Server còn đang chạy không, rồi bấm lại nút " Sửa tường lửa".`;
        addLog("alert", ` ${message}`);
        await showNoticeModal({ title: "Sửa tường lửa thất bại", message });
      } finally {
        clearTimeout(timer);
        firewallRepairInFlight = false;
        setFirewallRepairButtonsBusy(false);
      }
    }

    async function probeServerConnection(manual = false) {
      if (manual && liveMode && forceDemoPreview) {
        forceDemoPreview = false;
        explicitDemoChoice = false;
        if (liveSnapshotRows && liveSnapshotStations) {
          rows = JSON.parse(JSON.stringify(liveSnapshotRows));
          stations = JSON.parse(JSON.stringify(liveSnapshotStations));
        }
        liveBackgroundBroadcast = false;
        liveBackgroundMobileLan = false;
        if (typeof restoreLiveExam === "function") restoreLiveExam();
        const collectBox = document.getElementById("collect-result");
        if (collectBox) collectBox.className = "collect-result";
        if (typeof refreshBroadcastStatus === "function") refreshBroadcastStatus();
        if (typeof refreshMobileLanStatus === "function") refreshMobileLanStatus();
        rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
        syncRowControls();
        updateConnectionBadge();
        await loadRooms();
        await pollLiveServer();
        loadFilePaths();
        classLogEverLive = true;
        loadClassLog();
        refreshPanelsForMode();
        addLog("info", "Đã chuyển về chế độ Live Server thật");
        if (serverInfo) updateFirewallBadge(serverInfo.firewall_state, serverInfo.firewall_message);
        return;
      }
      try {
        const info = await fetchJsonWithTimeout(`${API_BASE}/api/info`, 1800);
        stopReconnect();
        if (!manual && explicitDemoChoice && forceDemoPreview) {
          // Giáo viên đã tự chọn Demo: server quay lại cũng không tự
          // kéo ra khỏi Demo; chỉ ghi nhận server thật ở nền.
          serverInfo = info;
          updateConnectionBadge();
          return;
        }
        const wasOffline = !liveMode;
        const wasDisconnected = liveDisconnected;
        liveMode = true;
        forceDemoPreview = false;
        explicitDemoChoice = false;
        clearLiveDisconnected();
        lastLiveDataAt = new Date();
        liveBackgroundBroadcast = false;
        liveBackgroundMobileLan = false;
        serverInfo = info;
        if (typeof restoreLiveExam === "function") restoreLiveExam();
        if (typeof updateMobileLanDot === "function") updateMobileLanDot(!!info.mobile_lan_enabled);
        if (typeof applyBroadcastStatus === "function" && typeof info.broadcast_active === "boolean") {
          applyBroadcastStatus({ active: info.broadcast_active, label: info.broadcast_label || "" });
        }
        if (typeof refreshBroadcastStatus === "function") refreshBroadcastStatus();
        // Learn the active room FIRST (app startup / reconnect):
        // loadServerLayout and the poll below persist the layout
        // locally, and with activeRoomId still null that wrote the
        // legacy single key, which then leaked across rooms. Room
        // adoption also migrates/removes any pre-existing legacy key.
        await loadRooms();
        await loadServerLayout();
        rows = liveMeta.rows.length ? [...liveMeta.rows] : [...DEFAULT_ROWS];
        syncRowControls();
        updateConnectionBadge();
        await pollLiveServer();
        loadFilePaths();
        classLogEverLive = true;
        loadClassLog();
        refreshPanelsForMode();
        if (!pollTimer) {
          pollTimer = setInterval(() => {
            if (liveMode && !forceDemoPreview && !editLayoutMode) {
              pollLiveServer();
            }
          }, 2500);
        }
        if (wasOffline || manual || wasDisconnected) {
          addLog("info", `Đã kết nối ${info.name} ${info.version} (TCP ${info.tcp_port})`);
        }
        // Refresh the firewall chip on every successful /api/info probe;
        // a non-ok state also writes one warning to the class log.
        updateFirewallBadge(info.firewall_state, info.firewall_message);
      } catch (err) {
        if (IS_MOBILE_LAN && !currentApiToken) {
          return;
        }
        handleLiveDisconnect();
        if (manual && !liveDisconnected) {
          addLog("alert", "[Demo] Chưa tìm thấy QLPM_AI_Server đang chạy — đang ở chế độ Demo, giao diện sẽ tự kết nối lại mỗi 3 giây");
        } else if (manual) {
          addLog("alert", `Vẫn chưa kết nối lại được Server LAN — giữ lưới máy thật, dữ liệu lúc ${formatLiveDataTime()}; giao diện tự thử lại mỗi 3 giây`);
        }
      }
    }

    function switchToDemoPreview() {
      // Chỉ đường này mở Demo, và chỉ khi giáo viên tự bấm chọn.
      explicitDemoChoice = true;
      if (liveMode && !forceDemoPreview) {
        liveSnapshotRows = JSON.parse(JSON.stringify(rows));
        liveSnapshotStations = JSON.parse(JSON.stringify(stations));
        clearLiveDisconnected();
        liveBackgroundBroadcast = !!((serverInfo && serverInfo.broadcast_active)
          || (typeof broadcastStatus !== "undefined" && broadcastStatus.active));
        liveBackgroundMobileLan = !!((serverInfo && serverInfo.mobile_lan_enabled)
          || (typeof mobileLanStatusData !== "undefined" && mobileLanStatusData && mobileLanStatusData.enabled && !mobileLanStatusData.demo));
      }
      forceDemoPreview = true;
      clearSensitiveDemoInputs();
      // Mỗi lần mở Demo nạp đúng phòng mẫu 40 máy/4 dãy (layout Demo cũ
      // trong localStorage được di trú ở loadLayoutFromStorage,
      // layout thật theo phòng không bị chạm tới).
      rows = [...DEFAULT_ROWS];
      stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));
      loadLayoutFromStorage();
      if (stations.length !== DEMO_MACHINE_COUNT || rows.length !== DEFAULT_ROWS.length) {
        rows = [...DEFAULT_ROWS];
        stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));
      }
      selectedUids.clear();
      selectAllExplicit = false;
      lastClickedUid = "";
      inspectedUid = "";
      inspectedId = "";
      // Demo preview must not keep showing a live "Đang chiếu" bar (its
      // Dừng chiếu would look like it stops the real broadcast). The
      // real status is re-read when returning to Live.
      if (typeof seedDemoBroadcast === "function") seedDemoBroadcast();
      else if (typeof resetBroadcastStatusInactive === "function") resetBroadcastStatusInactive();
      syncRowControls();
      updateConnectionBadge();
      updateFirewallBadge(null, "", { neutral: true });
      updateFilesPanel();
      if (typeof activateDemoExam === "function") activateDemoExam();
      const collectBox = document.getElementById("collect-result");
      if (collectBox) collectBox.className = "collect-result";
      refreshPanelsForMode();
      renderGrid();
      addLog("info", `[Demo] Xem thử Demo · 40 máy mẫu (4 dãy x 10): cùng giao diện thật, chỉ khác dữ liệu giả, lệnh chỉ mô phỏng không gửi máy thật. Ảnh màn hình/file/QR-PIN/tường lửa/ca thi thật không chạy trong Demo.${liveBackgroundWarning()} Bấm huy hiệu Demo trên tiêu đề để quay lại Live Server.`);
    }

    function mergeLiveStations(liveList) {
      const prevByMachine = new Map(stations.map(s => [s.machineId || s.uid, s]));
      const connectedIds = new Set();
      const nextStations = [];

      liveList.filter(st => !String(st.machine_id || "").startsWith("DIAG-")).forEach((st, idx) => {
        connectedIds.add(st.machine_id);
        const meta = liveMeta.machines[st.machine_id] || {};
        const prev = prevByMachine.get(st.machine_id);
        const assignedRow = meta.row && rows.includes(meta.row)
          ? meta.row
          : rows[idx % rows.length];
        const label = meta.id || st.machine_id;
        const appName = st.active_app || "Desktop sạch";
        const appTitle = st.window_title || appName;
        const hasViolations = (st.violations_count || 0) > 0;
        const collected = Array.isArray(st.collected_files) ? st.collected_files : [];
        const studentMessage = st.student_message && typeof st.student_message === "object"
          ? String(st.student_message.text || st.student_message.message || st.student_message.content || "")
          : String(st.student_message || "");
        // Number bubble / communication / rules: trust the server when it
        // reports a field; while that side is being completed, keep the
        // last known value instead of flickering back to defaults on
        // every poll. Chat still defaults closed for a brand-new machine.
        const hasField = (obj, key) => obj && Object.prototype.hasOwnProperty.call(obj, key)
          && obj[key] !== null && obj[key] !== undefined;
        // Saved number wins over an empty server value: the number is
        // entered once and only changes when the teacher retypes it.
        const serverNumber = normalizeMachineNumber(
          hasField(st, "machine_number") ? st.machine_number
            : (hasField(st, "machineNumber") ? st.machineNumber : ""));
        const machineNumber = serverNumber
          || normalizeMachineNumber(prev && prev.machine_number)
          || normalizeMachineNumber(meta.machine_number);
        // Windows user name: server user_name (kept from Hello); older
        // servers only send student_name, which starts as USERNAME and
        // becomes "Họ tên (Lớp)" after check-in, so infer it before that.
        const inferredUser = st.student_name && !/\([^)]*\)\s*$/.test(String(st.student_name).trim())
          ? String(st.student_name).trim() : "";
        const userName = String(st.user_name || st.username || "").trim()
          || (prev && prev.user_name) || meta.user_name || inferredUser;
        const chatEnabled = hasField(st, "chat_enabled") ? st.chat_enabled
          : (hasField(st, "chatEnabled") ? st.chatEnabled : (prev ? prev.chat_enabled : false));
        const bubbleEnabled = hasField(st, "bubble_enabled") ? st.bubble_enabled
          : (hasField(st, "bubbleEnabled") ? st.bubbleEnabled : (prev ? prev.bubble_enabled : false));
        const bubbleLocked = hasField(st, "bubble_locked") ? st.bubble_locked
          : (hasField(st, "bubbleLocked") ? st.bubbleLocked : (prev ? prev.bubble_locked : false));
        const reportedRules = {};
        CLASS_RULE_KEYS.forEach(key => {
          reportedRules[key] = ruleValueOf(st, key);
          if (reportedRules[key] === null && prev) reportedRules[key] = ruleValueOf(prev, key);
        });

        const item = {
          uid: `live_${st.machine_id}`,
          machineId: st.machine_id,
          id: label,
          row: assignedRow,
          hostname: st.hostname || st.machine_id,
          user_name: userName,
          student: st.student_name || userName || "",
          mac: st.mac_address || meta.mac || "",
          peerAddr: st.peer_addr || "",
          appType: inferAppType(appName),
          appName,
          app: appTitle,
          runningApps: Array.isArray(st.running_apps) ? st.running_apps : [],
          cpu: Number(st.cpu_pct || 0),
          ram: Number(st.ram_pct || 0),
          status: hasViolations ? "alert" : (st.locked ? "locked" : "online"),
          machine_number: machineNumber,
          chat_enabled: chatEnabled,
          bubble_enabled: bubbleEnabled,
          bubble_locked: bubbleLocked,
          rules: reportedRules,
          hand: !!st.hand,
          student_message: studentMessage,
          checkin_pending: !!st.checkin_pending,
          usb_locked: hasField(st, "usb_locked") ? st.usb_locked
            : (prev ? prev.usb_locked : null),
          usb_lock_error: hasField(st, "usb_lock_error") ? String(st.usb_lock_error || "")
            : (prev ? String(prev.usb_lock_error || "") : ""),
          agent_version: hasField(st, "agent_version") ? String(st.agent_version || "") : (prev ? prev.agent_version || "" : ""),
          update_supported: hasField(st, "update_supported") ? !!st.update_supported : (prev ? !!prev.update_supported : false),
          update_state: hasField(st, "update_state") ? String(st.update_state || "") : (prev ? prev.update_state || "" : ""),
          update_percent: hasField(st, "update_percent") ? Number(st.update_percent || 0) : (prev ? prev.update_percent || 0 : 0),
          update_message: hasField(st, "update_message") ? String(st.update_message || "") : (prev ? prev.update_message || "" : ""),
          collected_dir: String(st.collected_dir || ""),
          last_collect_summary: ("last_collect_summary" in st ? st.last_collect_summary : null),
          alert: hasViolations,
          locked: !!st.locked,
          blank: prev ? !!prev.blank && !!st.locked : false,
          submitted: collected.length > 0,
          collectedFiles: collected,
          hasThumb: !!st.has_thumb,
          thumbSize: Number(st.thumb_size || 0),
          thumbFormat: st.thumb_format || "jpeg",
          thumbSeq: Number(st.thumb_seq || 0),
          // Since when this connected machine has had no picture at all /
          // the same frozen picture, so the card can switch to the blue
          // flashing "!" screen instead of pretending all is well.
          thumbMissingSince: st.has_thumb ? 0
            : (prev && prev.status !== "offline" && !prev.hasThumb && prev.thumbMissingSince
              ? prev.thumbMissingSince : Date.now()),
          thumbSeqSince: st.has_thumb
            ? (prev && prev.status !== "offline" && prev.hasThumb
                && prev.thumbSeq === Number(st.thumb_seq || 0) && prev.thumbSeqSince
              ? prev.thumbSeqSince : Date.now())
            : 0,
          violationsCount: Number(st.violations_count || 0),
          lastAck: st.last_ack || null,
          mode: "normal",
          examSet: meta.examSet || (idx % 2 === 0 ? "Đề Lẻ" : "Đề Chẵn")
        };

        ensureStationSignals(item);
        if (item.usb_lock_error) {
          const usbKey = `${item.machineId}:${item.usb_lock_error}`;
          if (!seenUsbErrorKeys.has(usbKey)) {
            seenUsbErrorKeys.add(usbKey);
            addLog("alert", `Lỗi USB ở ${stationNumberLabel(item)} (${stationDisplayName(item)}): ${item.usb_lock_error}`);
          }
        } else {
          seenUsbErrorKeys.forEach(k => {
            if (k.startsWith(`${item.machineId}:`)) seenUsbErrorKeys.delete(k);
          });
        }
        item.submitted = collected.length > 0 || collectSummaryInfo(item).files > 0;
        if (prev) {
          ensureStationSignals(prev);
          if (item.student_message && item.student_message !== prev.student_message) {
            addLog("hand", ` ${stationNumberLabel(item)} (${item.student}) gửi tin nhắn: ${item.student_message}`);
          } else if (item.hand && !prev.hand) {
            addLog("hand", ` ${stationNumberLabel(item)} (${item.student}) đang giơ tay`);
          }
          if (item.checkin_pending && !prev.checkin_pending) {
            addLog("info", ` ${item.id} (${item.student}) đang chờ điểm danh`);
          }
        }

        // Remember known machine metadata (especially MAC for Wake-on-LAN)
        liveMeta.machines[st.machine_id] = {
          id: item.id,
          row: item.row,
          order: meta.order ?? idx,
          mac: item.mac,
          hostname: item.hostname,
          student: item.student,
          user_name: item.user_name || meta.user_name || "",
          machine_number: item.machine_number || meta.machine_number || "",
          examSet: item.examSet
        };
        if (!liveMeta.order.includes(st.machine_id)) {
          liveMeta.order.push(st.machine_id);
        }
        nextStations.push(item);
      });

      // Keep previously seen stations as offline cards (enables 1-click Wake-on-LAN)
      for (const machineId of liveMeta.order) {
        if (connectedIds.has(machineId)) continue;
        const meta = liveMeta.machines[machineId];
        if (!meta) continue;
        const assignedRow = meta.row && rows.includes(meta.row) ? meta.row : rows[0];
        const prevOffline = prevByMachine.get(machineId);
        nextStations.push({
          uid: `live_${machineId}`,
          machineId,
          id: meta.id || machineId,
          row: assignedRow,
          hostname: meta.hostname || machineId,
          user_name: meta.user_name || (prevOffline && prevOffline.user_name) || "",
          student: meta.student || meta.user_name || "",
          mac: meta.mac || "",
          peerAddr: "",
          appType: "offline",
          appName: "Ngoại tuyến",
          app: "Ngoại tuyến (sẵn sàng Wake-on-LAN)",
          runningApps: [],
          cpu: 0,
          ram: 0,
          status: "offline",
          machine_number: normalizeMachineNumber(meta.machine_number)
            || normalizeMachineNumber(prevOffline && prevOffline.machine_number) || "",
          chat_enabled: prevOffline ? !!prevOffline.chat_enabled : false,
          bubble_enabled: prevOffline ? !!prevOffline.bubble_enabled : false,
          bubble_locked: prevOffline ? !!prevOffline.bubble_locked : false,
          rules: prevOffline && prevOffline.rules ? { ...prevOffline.rules } : {},
          hand: false,
          student_message: "",
          checkin_pending: false,
          usb_locked: prevOffline ? prevOffline.usb_locked : null,
          usb_lock_error: prevOffline ? String(prevOffline.usb_lock_error || "") : "",
          collected_dir: "",
          last_collect_summary: null,
          alert: false,
          locked: false,
          blank: false,
          submitted: false,
          collectedFiles: [],
          hasThumb: false,
          thumbSize: 0,
          thumbFormat: "jpeg",
          thumbSeq: 0,
          thumbMissingSince: 0,
          thumbSeqSince: 0,
          violationsCount: 0,
          lastAck: null,
          mode: "normal",
          examSet: meta.examSet || "Đề Lẻ"
        });
      }

      // Sort by saved custom order
      const orderIdx = new Map(liveMeta.order.map((id, i) => [id, i]));
      nextStations.sort((a, b) => (orderIdx.get(a.machineId) ?? 9999) - (orderIdx.get(b.machineId) ?? 9999));

      stations = nextStations;
      stations.forEach(ensureStationSignals);
      syncClassroomRulesFromStations();
      // Inspected machine gone from the room: clear it instead of
      // silently re-pointing the inspector at stations[0].
      if (inspectedUid && !stations.some(s => s.uid === inspectedUid)) {
        inspectedUid = "";
        inspectedId = "";
      }
      saveLiveMeta(false);
    }

    function setPollLiveButtonsScanning(scanning) {
      document.querySelectorAll('[data-action="poll-live"]').forEach(btn => {
        btn.disabled = scanning;
        setBtnLabel(btn, "refresh", scanning ? "Đang quét..." : "Quét lại ngay");
        btn.classList.toggle("opacity-60", scanning);
        btn.classList.toggle("cursor-wait", scanning);
        btn.classList.toggle("cursor-pointer", !scanning);
      });
    }

    async function pollLiveServer(manual = false) {
      if (!liveMode || forceDemoPreview || liveDisconnected) {
        if (manual) {
          // Button is still on screen after a server drop: a manual scan
          // should visibly retry the connection instead of doing nothing.
          setPollLiveButtonsScanning(true);
          try {
            await probeServerConnection(true);
          } finally {
            setPollLiveButtonsScanning(false);
          }
        }
        return;
      }
      if (pollPromise) {
        // Never overlap polls. A manual click during an automatic poll is
        // queued and run once right after, so it always gets fresh data
        // and visible feedback instead of being swallowed.
        if (manual) {
          manualPollQueued = true;
          setPollLiveButtonsScanning(true);
        }
        return pollPromise;
      }
      if (manual) setPollLiveButtonsScanning(true);
      const epoch = roomSwitchEpoch;
      pollPromise = (async () => {
        try {
          const [liveList, acks, violations, connEvents, bcSnap] = await Promise.all([
            fetchJsonWithTimeout(`${API_BASE}/api/stations`, 2500),
            fetchJsonWithTimeout(`${API_BASE}/api/acks`, 2500).catch(() => []),
            fetchJsonWithTimeout(`${API_BASE}/api/violations`, 2500).catch(() => []),
            fetchJsonWithTimeout(`${API_BASE}/api/connection-events`, 2500).catch(() => []),
            fetchJsonWithTimeout(`${API_BASE}/api/broadcast/status`, 2000).catch(() => null)
          ]);
          // Room switched mid-poll: everything fetched belongs to the
          // previous room. Discard it; the queued/interval poll for the
          // new room repopulates the grid.
          if (epoch !== roomSwitchEpoch) return;
          if (bcSnap && typeof applyBroadcastStatus === "function") applyBroadcastStatus(bcSnap);
          if (Array.isArray(connEvents)) {
            connEvents.slice().reverse().forEach(ev => {
              if (!seenConnEventIds.has(ev.id)) {
                seenConnEventIds.add(ev.id);
                if (ev.kind === "diagnostic") {
                  addLog("info", ` ${ev.peer_addr}: ${ev.reason}`);
                } else if (ev.kind === "probe") {
                  addLog("info", ` ${ev.peer_addr}: ${ev.reason}`);
                } else if (ev.kind === "disconnected") {
                  addLog("alert", `Máy ${ev.machine_id || "?"} (${ev.peer_addr}): ${ev.reason}`);
                } else if (ev.accepted) {
                  addLog("info", ` Máy ${ev.machine_id || "?"} (${ev.peer_addr}) đã kết nối thành công`);
                } else {
                  addLog("alert", `Máy ${ev.machine_id || "?"} (${ev.peer_addr}) bị từ chối kết nối: ${ev.reason}`);
                }
              }
            });
          }
          thumbTick = Date.now();
          lastLiveDataAt = new Date();
          mergeLiveStations(Array.isArray(liveList) ? liveList : []);
          if (Array.isArray(acks)) {
            acks.slice().reverse().forEach(ack => {
              const key = `${ack.machine_id}:${ack.request_id}:${ack.summary}`;
              if (!seenAckKeys.has(key)) {
                seenAckKeys.add(key);
                addLog(ack.ok ? "info" : "alert", `[${ack.machine_id}] ${ack.summary}`);
              }
            });
          }
          if (Array.isArray(violations)) {
            violations.slice().reverse().forEach(v => {
              const key = `${v.timestamp_iso}:${v.machine_id}:${v.matched_rule}`;
              if (!seenViolationKeys.has(key)) {
                seenViolationKeys.add(key);
                addLog("alert", ` [${v.machine_id}] ${v.category}: ${v.detail}`);
              }
            });
          }
          renderGrid();
          refreshOpenRemoteModal();
          if (manual) {
            const onlineCount = stations.filter(s => s.status !== "offline").length;
            addLog("info", onlineCount > 0
              ? ` Đã quét xong: ${onlineCount} máy đang kết nối`
              : " Đã quét xong: chưa có máy học sinh nào đang kết nối — kiểm tra máy học sinh đã cài đặt và chọn đúng tên phòng, mã phòng chưa"
                + (currentFirewallState && currentFirewallState !== "ok"
                  ? "; tường lửa chưa mở cổng điều khiển, hãy bấm nút \" Sửa tường lửa\" ở header"
                  : ""));
          }
        } catch (err) {
          if (epoch !== roomSwitchEpoch) return;
          if (IS_MOBILE_LAN && !currentApiToken) return;
          // Server may have restarted (new token): drop to offline state and
          // keep probing; a page reload is still needed for the new token,
          // so tell the teacher instead of silently freezing the grid.
          handleLiveDisconnect();
          if (manual) {
            addLog("alert", ` Quét lại thất bại: không liên lạc được với máy chủ QLPM-AI (${err && err.message ? err.message : err}) — giao diện sẽ tự kết nối lại mỗi 3 giây, nếu vẫn không được hãy tải lại trang`);
          }
        }
      })();
      try {
        await pollPromise;
      } finally {
        pollPromise = null;
        if (manualPollQueued) {
          manualPollQueued = false;
          await pollLiveServer(true);
        } else if (manual) {
          setPollLiveButtonsScanning(false);
        }
      }
    }

    // Returns "targets=all" for the whole room (no selection, or explicit
    // select-all), an explicit id list for a selection, or null when the
    // selection has no online machine left — callers must then STOP and must
    // never fall back to the whole room.
    function targetQueryParam(targets) {
      if (!liveMode || forceDemoPreview) return "";
      if (selectAllExplicit || selectedUids.size === 0) return "targets=all";
      const ids = targets.map(s => s.machineId).filter(Boolean);
      if (!ids.length) return null;
      return `targets=${encodeURIComponent(ids.join(","))}`;
    }

    async function postApi(path, body = null) {
      const opts = { method: "POST", headers: authHeaders() };
      if (body !== null) {
        opts.body = body;
      }
      const res = await fetch(`${API_BASE}${path}`, opts);
      if (res.status === 401 && IS_MOBILE_LAN && typeof handleMobileUnauthorized === "function") {
        handleMobileUnauthorized();
      }
      let data = {};
      try {
        data = await res.json();
      } catch (e) {
        data = { ok: res.ok, error: `HTTP ${res.status}` };
      }
      if (!res.ok || data.ok === false) {
        throw new Error(data.error || `HTTP ${res.status}`);
      }
      setTimeout(() => {
        if (liveMode && !forceDemoPreview) pollLiveServer();
      }, 350);
      return data;
    }

