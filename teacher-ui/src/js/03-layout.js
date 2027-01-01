    function loadLiveMeta() {
      try {
        const raw = localStorage.getItem(LIVE_LAYOUT_KEY);
        if (raw) parseLiveMetaInto(raw);
      } catch (e) {}
    }

    // Load one room's layout from its own key only (never the legacy or
    // another room's key). Returns false when the room has none saved.
    function loadLiveMetaForRoom(roomId) {
      liveMeta = { rows: [...DEFAULT_ROWS], machines: {}, order: [] };
      if (!roomId) return false;
      try {
        const raw = localStorage.getItem(liveLayoutKey(roomId));
        if (!raw) return false;
        parseLiveMetaInto(raw);
        return true;
      } catch (e) {
        return false;
      }
    }

    async function loadServerLayout() {
      const epoch = roomSwitchEpoch;
      const roomId = activeRoomId;
      try {
        const parsed = await fetchJsonWithTimeout(`${API_BASE}/api/layout`, 2000);
        // Room switched while fetching: this layout belongs to the old
        // room; dropping it prevents cross-room contamination.
        if (epoch !== roomSwitchEpoch || roomId !== activeRoomId) return;
        if (parsed && typeof parsed === "object") {
          if (Array.isArray(parsed.rows) && parsed.rows.length) liveMeta.rows = parsed.rows;
          if (parsed.machines && typeof parsed.machines === "object") {
            // Merge instead of replace: an older server layout without
            // machine_number/user_name must not erase values saved here.
            const local = liveMeta.machines || {};
            const merged = {};
            new Set([...Object.keys(local), ...Object.keys(parsed.machines)]).forEach(key => {
              const loc = local[key] || {};
              const srv = parsed.machines[key] || {};
              merged[key] = {
                ...loc, ...srv,
                mac: srv.mac || loc.mac || "",
                hostname: srv.hostname || loc.hostname || "",
                student: srv.student || loc.student || "",
                user_name: srv.user_name || loc.user_name || "",
                machine_number: normalizeMachineNumber(srv.machine_number)
                  || normalizeMachineNumber(loc.machine_number) || ""
              };
            });
            liveMeta.machines = merged;
          }
          if (Array.isArray(parsed.order)) {
            const extra = (liveMeta.order || []).filter(id => !parsed.order.includes(id));
            liveMeta.order = [...parsed.order, ...extra];
          }
          // Never (re)create the legacy key: with the room unknown the
          // server layout stays in memory and is migrated to the
          // room's own key once loadRooms() answers.
          if (roomId) {
            localStorage.setItem(liveLayoutKey(roomId), JSON.stringify(liveMeta));
          }
        }
      } catch (e) {}
    }

    function saveServerLayout(immediate = false) {
      if (!liveMode || forceDemoPreview) return;
      // Snapshot now and re-check the epoch at send time: a debounced
      // save scheduled in the previous room must never POST that room's
      // layout into the room switched to in the meantime.
      const epoch = roomSwitchEpoch;
      const body = JSON.stringify(liveMeta);
      const send = () => {
        if (epoch !== roomSwitchEpoch) return;
        fetch(`${API_BASE}/api/layout`, {
          method: "POST",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body
        }).catch(() => {});
      };
      if (layoutSaveTimer) clearTimeout(layoutSaveTimer);
      if (immediate) send();
      else layoutSaveTimer = setTimeout(send, 400);
    }

    function saveLiveMeta(syncServer = false) {
      try {
        liveMeta.rows = [...rows];
        liveMeta.order = stations.map(s => s.machineId || s.uid);
        stations.forEach((s, idx) => {
          const key = s.machineId || s.uid;
          const old = liveMeta.machines[key] || {};
          liveMeta.machines[key] = {
            id: s.id,
            row: s.row,
            order: idx,
            mac: s.mac || old.mac || "",
            hostname: s.hostname || old.hostname || "",
            student: s.student || old.student || "",
            user_name: s.user_name || old.user_name || "",
            // A saved number is only changed by the teacher typing a new
            // one; an empty station value must never erase it.
            machine_number: normalizeMachineNumber(s.machine_number)
              || normalizeMachineNumber(old.machine_number) || "",
            examSet: s.examSet || (idx % 2 === 0 ? "Đề Lẻ" : "Đề Chẵn")
          };
        });
        // Room-scoped key only; writing the legacy key here (room not
        // known yet) is what let one room's layout leak into another.
        if (activeRoomId) {
          localStorage.setItem(liveLayoutKey(), JSON.stringify(liveMeta));
        }
        if (syncServer) saveServerLayout(false);
      } catch (e) {}
    }

    // Layout Demo cũ (2 dãy, đúng mẫu cũ s1..s12/MAY01..MAY12 của
    // bản trước) đã lưu trong localStorage phải di trú sang phòng mẫu
    // 40 máy, nếu không mở Demo vẫn thấy mẫu cũ. Chỉ nhận diện đúng
    // mẫu cũ đó; layout thật nằm ở khóa riêng theo phòng (liveMeta)
    // nên không bị chạm tới, layout Demo tự chỉnh khác mẫu cũ giữ nguyên.
    function isLegacyDemoLayout(parsed) {
      if (!parsed || !Array.isArray(parsed.rows) || !Array.isArray(parsed.stations)) return false;
      if (parsed.demoLayoutVersion >= DEMO_LAYOUT_VERSION) return false;
      if (parsed.rows.length !== 2 || parsed.stations.length !== 12) return false;
      return parsed.stations.every((st, i) => st
        && st.uid === `s${i + 1}`
        && st.machineId === `MAY${String(i + 1).padStart(2, "0")}`
        && st.id === `MÁY ${String(i + 1).padStart(2, "0")}`);
    }
    function loadLayoutFromStorage() {
      try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return;
        const parsed = JSON.parse(raw);
        if (isLegacyDemoLayout(parsed)) {
          rows = [...DEFAULT_ROWS];
          stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));
          localStorage.setItem(STORAGE_KEY, JSON.stringify(
            { rows, stations, demo: true, demoLayoutVersion: DEMO_LAYOUT_VERSION }));
          return;
        }
        if (Array.isArray(parsed.rows) && parsed.rows.length) rows = parsed.rows;
        if (Array.isArray(parsed.stations) && parsed.stations.length) stations = parsed.stations;
      } catch (e) {}
    }

    function saveLayoutToStorage(notify = false) {
      try {
        if (liveMode && !forceDemoPreview) {
          saveLiveMeta(true);
          if (notify) saveServerLayout(true);
        } else {
          localStorage.setItem(STORAGE_KEY, JSON.stringify({ rows, stations, demo: true, demoLayoutVersion: DEMO_LAYOUT_VERSION }));
        }
        if (notify) addLog("info", `Đã lưu sơ đồ phòng máy (${rows.length} dãy, ${stations.length} máy)`);
      } catch (e) {}
    }

    function resetDefaultLayout() {
      if (liveMode && !forceDemoPreview) {
        // Resetting the layout keeps saved machine numbers / user names:
        // they are entered once and only change when the teacher retypes.
        const preserved = {};
        Object.entries(liveMeta.machines || {}).forEach(([key, v]) => {
          preserved[key] = {
            mac: v.mac || "", hostname: v.hostname || "",
            student: v.student || "", user_name: v.user_name || "",
            machine_number: v.machine_number || ""
          };
        });
        liveMeta = { rows: [...DEFAULT_ROWS], machines: preserved, order: Object.keys(preserved) };
        localStorage.removeItem(liveLayoutKey());
        if (activeRoomId) localStorage.removeItem(LIVE_LAYOUT_KEY);
        rows = [...DEFAULT_ROWS];
        saveServerLayout(true);
        syncRowControls();
        pollLiveServer();
        addLog("info", "Đã khôi phục sơ đồ phòng máy Live về mặc định");
        return;
      }
      rows = [...DEFAULT_ROWS];
      stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));
      localStorage.removeItem(STORAGE_KEY);
      syncRowControls();
      renderGrid();
      addLog("info", "[Demo] Đã khôi phục phòng mẫu mặc định (4 dãy, 40 máy mẫu, dữ liệu giả)");
    }

    loadLayoutFromStorage();
    loadLiveMeta();


    // === LAYOUT FOCUS & DRAWERS ===
    function setLeftSidebarVisible(visible) {
      const sidebar = document.getElementById("left-sidebar");
      const edge = document.getElementById("btn-filter-edge");
      if (sidebar) sidebar.classList.toggle("hidden", !visible);
      if (edge) {
        edge.textContent = visible ? "‹" : "›";
        edge.setAttribute("aria-expanded", visible ? "true" : "false");
        edge.title = visible
          ? "Ẩn bộ lọc giám sát (trả toàn bộ chiều rộng cho lưới máy)"
          : "Mở bộ lọc giám sát (đẩy lưới máy sang phải)";
      }
    }
    function toggleLeftSidebar() {
      const sidebar = document.getElementById("left-sidebar");
      const willOpen = sidebar.classList.contains("hidden");
      if (willOpen) closeAllPopups("left-sidebar");
      setLeftSidebarVisible(willOpen);
    }

    function toggleRightDrawer(forceOpen = null) {
      const drawer = document.getElementById("right-drawer");
      const willOpen = forceOpen === true || (forceOpen === null && drawer.classList.contains("hidden"));
      if (willOpen) closeAllPopups("right-drawer");
      drawer.classList.toggle("hidden", !willOpen);
    }

    function toggleFocusMode() {
      focusMode = !focusMode;
      const left = document.getElementById("left-sidebar");
      const right = document.getElementById("right-drawer");
      const btn = document.getElementById("btn-focus");
      if (focusMode) {
        setLeftSidebarVisible(false);
        right.classList.add("hidden");
        closeOverlayPanel("communication-panel");
        closeOverlayPanel("rules-panel");
        setBtnLabel(btn, "eye", "Thoát chế độ tập trung");
        addLog("info", "Tập trung giám sát: đã ẩn các bảng phụ");
      } else {
        setBtnLabel(btn, "eye", "Tập trung giám sát");
      }
    }

    // Chế độ đơn giản (giáo viên mới) + cỡ chữ lớn (máy chiếu), ghi nhớ.
    const SIMPLE_MODE_KEY = "qlpm_ai_simple_mode_v1";
    const LARGE_TEXT_KEY = "qlpm_ai_large_text_v1";
    let simpleMode = (() => {
      try { return localStorage.getItem(SIMPLE_MODE_KEY) === "1"; } catch (e) { return false; }
    })();
    let largeText = (() => {
      try { return localStorage.getItem(LARGE_TEXT_KEY) === "1"; } catch (e) { return false; }
    })();
    function applyDisplayModes(rerender = true) {
      document.body.classList.toggle("simple-mode", simpleMode);
      document.body.classList.toggle("large-text", largeText);
      const sb = document.getElementById("btn-simple-mode");
      if (sb) {
        sb.setAttribute("aria-pressed", simpleMode ? "true" : "false");
        setBtnLabel(sb, "eye", simpleMode ? "Hiện đầy đủ" : "Chế độ đơn giản");
      }
      const lb = document.getElementById("btn-large-text");
      if (lb) {
        lb.setAttribute("aria-pressed", largeText ? "true" : "false");
        setBtnLabel(lb, "hash", largeText ? "Cỡ chữ thường" : "Cỡ chữ lớn");
      }
      if (rerender && typeof renderGrid === "function") renderGrid();
    }
    function toggleSimpleMode() {
      simpleMode = !simpleMode;
      try { localStorage.setItem(SIMPLE_MODE_KEY, simpleMode ? "1" : "0"); } catch (e) {}
      applyDisplayModes(false);
      addLog("info", simpleMode
        ? "Chế độ đơn giản: chỉ hiện Khóa/Chặn, Gửi/Thu, Kiểm tra, Trình chiếu (Cài đặt > Hiện đầy đủ để quay lại)"
        : "Đã hiện đầy đủ các nhóm lệnh");
    }
    function toggleLargeText() {
      largeText = !largeText;
      try { localStorage.setItem(LARGE_TEXT_KEY, largeText ? "1" : "0"); } catch (e) {}
      applyDisplayModes(true);
    }

    function setViewMode(mode) {
      viewMode = mode;
      const grouped = document.getElementById("mode-grouped");
      const flat = document.getElementById("mode-flat");
      if (grouped) {
        grouped.classList.toggle("active", mode === "grouped");
        grouped.setAttribute("aria-pressed", mode === "grouped" ? "true" : "false");
      }
      if (flat) {
        flat.classList.toggle("active", mode === "flat");
        flat.setAttribute("aria-pressed", mode === "flat" ? "true" : "false");
      }
      renderGrid();
    }

    // === CUSTOM ROWS & MACHINE NUMBERING ===
    function toggleEditLayout() {
      editLayoutMode = !editLayoutMode;
      const ed = document.getElementById("layout-editor");
      const btn = document.getElementById("btn-edit-layout");
      if (editLayoutMode) {
        closeAllPopups("layout-editor");
        ed.classList.remove("hidden");
        setBtnLabel(btn, "check", "Đang chỉnh sơ đồ");
      } else {
        ed.classList.add("hidden");
        setBtnLabel(btn, "layout", "Sắp xếp dãy & số máy");
        saveLayoutToStorage(false);
      }
      syncRowControls();
      renderGrid();
    }

    function syncRowControls() {
      const sel = document.getElementById("row-select");
      const prev = sel.value || "all";
      sel.innerHTML = `<option value="all">Tất cả (${rows.length} dãy)</option>` +
        rows.map(r => `<option value="${escapeHtml(r)}">${escapeHtml(r)}</option>`).join("");
      sel.value = rows.includes(prev) ? prev : "all";

      const list = document.getElementById("rows-manager-list");
      list.innerHTML = rows.map((r, idx) => `
        <div class="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-[#ffffff] border border-[#cde3e9]">
          <input type="text" value="${escapeHtml(r)}" data-field="row-name" data-row-idx="${idx}" class="w-20 text-xs font-semibold text-[#1e293b] bg-transparent focus:outline-none focus:border-b focus:border-[#157a94]" />
          ${rows.length > 1 ? `<button data-action="delete-row" data-row-idx="${idx}" title="Xóa dãy này" class="icon-btn">${icon("x", "ic-sm")}</button>` : ``}
        </div>
`).join("");
    }

    function addCustomRow() {
      const inp = document.getElementById("new-row-name");
      const name = inp.value.trim();
      if (!name) return;
      if (rows.includes(name)) {
        addLog("alert", `Dãy "${name}" đã tồn tại`);
        return;
      }
      rows.push(name);
      inp.value = "";
      syncRowControls();
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã thêm dãy mới: ${name}`);
    }

    function renameRow(idx, newName) {
      const clean = newName.trim();
      const old = rows[idx];
      if (!clean || clean === old || rows.includes(clean)) {
        syncRowControls();
        return;
      }
      rows[idx] = clean;
      stations.forEach(s => { if (s.row === old) s.row = clean; });
      syncRowControls();
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã đổi tên "${old}" → "${clean}"`);
    }

    function deleteRow(idx) {
      if (rows.length <= 1) return;
      const removed = rows[idx];
      rows.splice(idx, 1);
      const fallback = rows[0];
      stations.forEach(s => { if (s.row === removed) s.row = fallback; });
      syncRowControls();
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã xóa "${removed}" (chuyển các máy sang "${fallback}")`);
    }

    function updateStationLabel(uid, newId) {
      const s = stations.find(x => x.uid === uid);
      if (!s || !newId.trim()) return;
      s.id = newId.trim();
      if (inspectedUid === uid) inspectedId = s.id;
      saveLayoutToStorage(false);
      renderInspector();
    }

    function updateStationRow(uid, newRow) {
      const s = stations.find(x => x.uid === uid);
      if (!s) return;
      s.row = newRow;
      saveLayoutToStorage(false);
      renderGrid();
    }

    function moveStation(uid, delta) {
      const idx = stations.findIndex(x => x.uid === uid);
      if (idx === -1) return;
      const target = idx + delta;
      if (target < 0 || target >= stations.length) return;
      const [item] = stations.splice(idx, 1);
      stations.splice(target, 0, item);
      saveLayoutToStorage(false);
      renderGrid();
    }

    function autoRenumberStations() {
      const prefix = document.getElementById("renumber-prefix").value || "MÁY ";
      let start = parseInt(document.getElementById("renumber-start").value, 10);
      if (isNaN(start) || start < 1) start = 1;
      const ordered = viewMode === "grouped"
        ? rows.flatMap(r => stations.filter(s => s.row === r))
        : stations;
      ordered.forEach((s, i) => {
        const num = start + i;
        s.id = `${prefix}${String(num).padStart(2, "0")}`;
        // The bubble number follows the renumbering, not just the label.
        s.machine_number = String(num).padStart(2, "0");
        delete machineNumberDrafts[s.uid];
        s.examSet = num % 2 === 1 ? "Đề Lẻ" : "Đề Chẵn";
      });
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã đánh số tự động lại ${ordered.length} máy (${prefix}${String(start).padStart(2, "0")}…)`);
      if (liveMode && !forceDemoPreview) {
        const withIds = ordered.filter(s => s.machineId);
        Promise.allSettled(withIds.map(s => postApi(
`/api/action/machine-number?number=${encodeURIComponent(s.machine_number)}&targets=${encodeURIComponent(s.machineId)}`)))
          .then(results => {
            const failed = results.filter(r => r.status === "rejected").length;
            if (failed) {
              addLog("alert", `Đánh số lại: ${failed}/${withIds.length} máy chưa lưu được số máy phía server (API /api/action/machine-number). Thầy bấm Lưu trên từng thẻ máy để thử lại.`);
            } else if (withIds.length) {
              addLog("info", `Đã lưu số máy mới phía server cho ${withIds.length} máy; bong bóng sẽ hiện đúng số mới.`);
            }
          });
      }
    }

    function addNewStation() {
      let num = stations.length + 1;
      while (stations.some(s => s.machineId === `MAY${String(num).padStart(2, "0")}`
          || s.machine_number === String(num).padStart(2, "0"))) num += 1;
      const targetRow = rows[rows.length - 1];
      const newUid = "s_" + Date.now() + "_" + num;
      const machineId = `MAY${String(num).padStart(2, "0")}`;
      const demoLayout = !liveMode || forceDemoPreview;
      stations.push({
        uid: newUid,
        machineId,
        machine_number: String(num).padStart(2, "0"),
        chat_enabled: false, bubble_enabled: false, bubble_locked: false,
        id: `MÁY ${String(num).padStart(2, "0")}`,
        row: targetRow,
        hostname: liveMode && !forceDemoPreview ? "" : `PHONGTIN-${String(num).padStart(2, "0")}`,
        user_name: liveMode && !forceDemoPreview ? "" : `hocsinh${String(num).padStart(2, "0")}`,
        student: liveMode && !forceDemoPreview ? "(Chờ kết nối)" : `Học sinh mẫu #${num} (7A9)`,
        mac: demoLayout ? `02:00:00:00:${String(Math.floor(num / 256)).padStart(2, "0")}:${String(num % 256).padStart(2, "0")}` : "",
        peerAddr: demoLayout ? `192.168.1.${100 + (num % 100)} (mẫu)` : "",
        appType: liveMode && !forceDemoPreview ? "offline" : ["word", "excel", "scratch", "ppt", "browser"][num % 5],
        appName: liveMode && !forceDemoPreview ? "Ngoại tuyến" : ["Word", "Excel", "Scratch 3", "PowerPoint", "Chrome"][num % 5],
        app: liveMode && !forceDemoPreview ? "Chờ máy trạm kết nối" : `Bài thực hành mẫu #${num}`,
        runningApps: liveMode && !forceDemoPreview ? [] : [["WINWORD.EXE"], ["EXCEL.EXE"], ["Scratch 3.exe"], ["POWERPNT.EXE"], ["chrome.exe (SGK Tin học 7)"]][num % 5],
        rules: { internet_lock: false, app_lock: true, sensitive_keywords: true, coccoc_lock: true },
        internet_lock: false, app_lock: true, sensitive_keywords: true, coccoc_lock: true,
        usb_locked: liveMode && !forceDemoPreview ? null : false, usb_lock_error: "",
        agent_version: "1.12.10", update_supported: true, update_state: "done",
        update_percent: 100, update_message: "",
        cpu: liveMode && !forceDemoPreview ? 0 : 16,
        ram: liveMode && !forceDemoPreview ? 0 : 41,
        status: liveMode && !forceDemoPreview ? "offline" : "online",
        hand: false, student_message: "", checkin_pending: false,
        collected_dir: "", last_collect_summary: null,
        alert: false, locked: false, blank: false, submitted: false,
        hasThumb: false, violationsCount: 0, collectedFiles: [],
        mode: "normal", examSet: num % 2 === 1 ? "Đề Lẻ" : "Đề Chẵn"
      });
      saveLayoutToStorage(false);
      renderGrid();
      if (typeof updateConnectionBadge === "function") updateConnectionBadge();
      addLog("info", `Đã thêm máy mới vào ${targetRow}`);
    }

    function removeStation(uid) {
      const idx = stations.findIndex(x => x.uid === uid);
      if (idx === -1) return;
      const removed = stations[idx];
      stations.splice(idx, 1);
      selectedUids.delete(uid);
      if (liveMode && !forceDemoPreview && removed.machineId) {
        delete liveMeta.machines[removed.machineId];
        liveMeta.order = liveMeta.order.filter(id => id !== removed.machineId);
      }
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã xóa ${removed.id} khỏi sơ đồ`);
    }

    // === DRAG & DROP HANDLERS ===
    function onDragStart(uid, ev, el) {
      if (ev.target && ev.target.closest
          && ev.target.closest("input, select, textarea, button, [data-machine-number-editor], [data-edit-bar]")) {
        ev.preventDefault();
        return;
      }
      if (!editLayoutMode) { ev.preventDefault(); return; }
      draggedUid = uid;
      ev.dataTransfer.effectAllowed = "move";
      if (el) el.classList.add("pc-dragging");
    }

    function onDragEnd(ev, el) {
      if (el) el.classList.remove("pc-dragging");
      document.querySelectorAll(".pc-drag-over").forEach(node => node.classList.remove("pc-drag-over"));
      draggedUid = null;
    }

    function onDragOver(ev, el) {
      if (!editLayoutMode || !draggedUid) return;
      ev.preventDefault();
      if (el) el.classList.add("pc-drag-over");
    }

    function onDragLeave(ev, el) {
      if (el) el.classList.remove("pc-drag-over");
    }

    function onDropCard(targetUid, ev) {
      if (!editLayoutMode || !draggedUid || draggedUid === targetUid) return;
      ev.preventDefault();
      const fromIdx = stations.findIndex(x => x.uid === draggedUid);
      const toIdx = stations.findIndex(x => x.uid === targetUid);
      if (fromIdx === -1 || toIdx === -1) return;
      const targetRow = stations[toIdx].row;
      const [moved] = stations.splice(fromIdx, 1);
      moved.row = targetRow;
      stations.splice(toIdx, 0, moved);
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã di chuyển ${moved.id} tới vị trí mới (${targetRow})`);
    }

    function onDropRowContainer(targetRow, ev) {
      if (!editLayoutMode || !draggedUid) return;
      ev.preventDefault();
      const moved = stations.find(x => x.uid === draggedUid);
      if (!moved || moved.row === targetRow) return;
      moved.row = targetRow;
      saveLayoutToStorage(false);
      renderGrid();
      addLog("info", `Đã chuyển ${moved.id} sang ${targetRow}`);
    }

