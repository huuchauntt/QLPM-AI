    // Class log entries, newest first. The server keeps today's log
    // (GET/POST /api/class-log) so reloading the page no longer loses it:
    // loaded entries are shown as-is and never posted back, every new
    // addLog() line is posted once. Demo mode never calls the API.
    const logs = [
      { time: currentHHMM(), type: "info", text: "Đang kết nối Server LAN...", placeholder: true }
    ];
    let classLogLoaded = false;
    let classLogLoading = false;
    let classLogEverLive = false;

    function currentHHMM() {
      const now = new Date();
      return String(now.getHours()).padStart(2, "0") + ":" + String(now.getMinutes()).padStart(2, "0");
    }

    function isRoutineScreenLog(type, text) {
      const value = String(text || "");
      const low = value.toLowerCase();
      const isError = type === "alert" || /(lỗi|thất bại|không thể|failed|error)/i.test(value);
      if (isError) return false;
      return /(chụp (lưu )?ảnh màn hình|ảnh màn hình mới|luồng xem|stream|thumbnail|thumb|screenshot|screen capture|refresh-thumb|stream-mode|live (jpeg|bmp)|hd \(1280|đang mở luồng)/i.test(low);
    }

    function persistClassLogEntry(entry) {
      // Fire-and-forget: a failed POST must never block the UI.
      if (!entry || entry.persisted || entry.placeholder || entry.demo) return;
      if (!liveMode || forceDemoPreview) return;
      entry.persisted = true;
      try {
        fetch(`${API_BASE}/api/class-log`, {
          method: "POST",
          cache: "no-store",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify({ type: entry.type, text: entry.text })
        }).catch(() => {});
      } catch (e) {}
    }

    function classLogDisplayTime(value) {
      const raw = String(value || "").trim();
      const iso = raw.match(/T(\d{2}:\d{2})/);
      if (iso) return iso[1];
      const hhmm = raw.match(/^(\d{2}:\d{2})/);
      if (hhmm) return hhmm[1];
      return raw ? raw.slice(0, 8) : currentHHMM();
    }

    async function loadClassLog() {
      if (classLogLoaded || classLogLoading) return;
      if (!liveMode || forceDemoPreview) return;
      classLogLoading = true;
      const epoch = roomSwitchEpoch;
      try {
        const data = await fetchJsonWithTimeout(`${API_BASE}/api/class-log`, 4000);
        // Room switched while fetching: these lines belong to the
        // previous room and must not merge into the new room's log.
        if (epoch !== roomSwitchEpoch) return;
        const entries = (Array.isArray(data && data.entries) ? data.entries : [])
          .filter(e => e && typeof e.text === "string" && e.text.trim())
          .map(e => ({
            time: classLogDisplayTime(e.time),
            type: ["info", "alert", "hand"].includes(e.type) ? e.type : "info",
            text: e.text,
            persisted: true,
            loaded: true
          }))
          .filter(e => !isRoutineScreenLog(e.type, e.text));
        classLogLoaded = true;
        if (entries.length) {
          // Server returns today in chronological order; the panel shows
          // newest first. A line this page already posted before the GET
          // landed is already on screen, so its loaded copy is skipped
          // instead of duplicated.
          const localKeys = new Map();
          logs.forEach(l => {
            const key = `${l.type}|${l.time}|${l.text}`;
            localKeys.set(key, (localKeys.get(key) || 0) + 1);
          });
          const loadedNewestFirst = entries.slice().reverse().filter(e => {
            const key = `${e.type}|${e.time}|${e.text}`;
            const seen = localKeys.get(key) || 0;
            if (seen > 0) { localKeys.set(key, seen - 1); return false; }
            return true;
          });
          const keptLocal = logs.filter(l => !l.placeholder);
          logs.length = 0;
          logs.push(...keptLocal, ...loadedNewestFirst);
        }
        renderLogs();
      } catch (err) {
        // Older server without /api/class-log: keep the in-page log and
        // retry on the next successful connection probe.
      } finally {
        // Only the current room's load owns the flag: a stale load
        // finishing after a switch must not clear the new load's flag.
        if (epoch === roomSwitchEpoch) classLogLoading = false;
      }
    }

    function addLog(type, text) {
      // No emoji in toast/log: strip pictographs from legacy messages.
      text = String(text || "")
        .replace(/[\u{1F000}-\u{1FAFF}\u{2300}-\u{27BF}\u{25A0}-\u{25FF}\uFE0F]/gu, "")
        .replace(/\s{2,}/g, " ").trim();
      if ((!liveMode || forceDemoPreview) && !/^\[?Demo\b/i.test(text)) text = `[Demo] ${text}`;
      const toast = document.getElementById("status-toast");
      if (toast) toast.textContent = text;
      // The class log is for teaching events, not the normal screenshot /
      // thumbnail / HD-stream heartbeat. Errors still pass through.
      if (isRoutineScreenLog(type, text)) return;
      const previous = logs[0];
      if (previous && previous.type === type && previous.text === text && previous.time === currentHHMM()) {
        renderLogs();
        return;
      }
      const entry = { time: currentHHMM(), type, text };
      // Chưa Live hoặc đang xem Demo đều là dòng giả: không bao giờ
      // gửi lên nhật ký lớp thật khi kết nối sau đó.
      if (!liveMode || forceDemoPreview) entry.demo = true;
      else persistClassLogEntry(entry);
      logs.unshift(entry);
      if (logs.length > 1000) logs.length = 1000;
      renderLogs();
    }

    function renderLogs() {
      const el = document.getElementById("event-log");
      if (!el) return;
      // Show every loaded line (the list scrolls), not just the newest few.
      const demo = !liveMode || forceDemoPreview;
      const visible = logs.filter(l => !l.placeholder && !!l.demo === demo
        && !isRoutineScreenLog(l.type, l.text));
      const count = document.getElementById("event-log-count");
      if (count) count.textContent = demo
        ? `Demo · ${visible.length} dòng mẫu`
        : (visible.length ? `${visible.length} dòng hôm nay` : "Live");
      el.innerHTML = visible.length ? visible.map(l => {
        const dot = l.type === "alert" ? "bg-[#fdb666]" : l.type === "hand" ? "bg-[#ffd467]" : "bg-[#157a94]";
        return `<li class="flex items-start gap-2 p-1.5 rounded-lg bg-[#f8fbfc] border border-[#e8f2f5]">
          <span class="w-2 h-2 rounded-full mt-1 shrink-0 ${dot}"></span>
          <div class="min-w-0">
            <span class="font-mono text-[#64748b] mr-1">${escapeHtml(l.time)}</span>
            ${l.demo ? `<span class="font-bold text-[#92400e] mr-1">[Demo]</span>` : ""}
            <span class="text-[#1e293b]">${escapeHtml(l.text)}</span>
          </div>
        </li>`;
      }).join("") : `<li class="p-2 rounded-lg bg-[#f8fbfc] border border-[#e8f2f5] text-[#64748b]">Chưa có sự kiện quan trọng.</li>`;
    }


    // === Row selection, inspector edits, attendance & activity log ===
    function selectRow(rowName, ev) {
      const rowStations = stations.filter(st => st.row === rowName && st.status !== "offline");
      if (!rowStations.length) {
        addLog("info", `${rowName} chưa có máy trực tuyến để chọn`);
        return;
      }
      if (ev && (ev.ctrlKey || ev.metaKey)) rowStations.forEach(st => selectedUids.add(st.uid));
      else selectedUids = new Set(rowStations.map(st => st.uid));
      selectAllExplicit = false;
      inspectedUid = rowStations[0].uid;
      inspectedId = rowStations[0].id;
      lastClickedUid = rowStations[0].uid;
      renderGrid();
    }

    function todayLocalDate() {
      const now = new Date();
      const pad = n => String(n).padStart(2, "0");
      return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
    }

    // Identifiers of the room currently being monitored: profile id
    // plus room name. Attendance rows carry the room NAME in `room`
    // (room_id/room_name accepted too), while activeRoomId is the
    // profile id, so match against both.
    function currentRoomIdentifiers() {
      const ids = new Set();
      if (activeRoomId) ids.add(String(activeRoomId).trim());
      const active = roomsState.find(r => r && r.active);
      if (active) {
        if (active.id) ids.add(String(active.id).trim());
        if (active.name) ids.add(String(active.name).trim());
      }
      if (serverInfo && serverInfo.room_name) {
        ids.add(String(serverInfo.room_name).trim());
      }
      ids.delete("");
      return ids;
    }

    // Pick the row the quick "Lưu tên" in the inspector must update:
    // same machine AND same (current) room, newest lesson first.
    // /api/attendance?room=current returns only the current room
    // (the server default), sorted by room/class/period,
    // so the old `.filter(machine).pop()` could land on another
    // room's row or an earlier period (e.g. class "7A10" sorts before
    // "7A9", Tiết 1 chiều before Tiết 5 sáng) and overwrite it.
    // Recency is checked_at first (period labels restart in the
    // afternoon: "Tiết 1 (chiều)" is after "Tiết 5 (sáng)"), then
    // period rank, then updated_at — updated_at alone would promote
    // an old period the teacher merely edited later.
    function pickLatestAttendanceEntry(entries, machineId) {
      const roomIds = currentRoomIdentifiers();
      if (!roomIds.size) return null; // room unknown: never guess a row
      const timeMs = (value) => {
        const ms = Date.parse(String(value || "").trim().replace(" ", "T"));
        return Number.isFinite(ms) ? ms : 0;
      };
      const periodRank = (value) => {
        const text = String(value || "");
        const match = text.match(/\d+/);
        if (!match) return 0;
        return Number(match[0]) + (/chiều/i.test(text) ? 5 : 0);
      };
      const candidates = (Array.isArray(entries) ? entries : [])
        .map((entry, index) => ({ entry, index }))
        .filter(({ entry }) => entry
          && String(entry.machine_id) === String(machineId)
          && [entry.room, entry.room_name, entry.room_id, entry.roomId]
            .some(room => roomIds.has(String(room || "").trim())));
      candidates.sort((a, b) =>
        (timeMs(a.entry.checked_at) - timeMs(b.entry.checked_at))
        || (periodRank(a.entry.period) - periodRank(b.entry.period))
        || (timeMs(a.entry.updated_at) - timeMs(b.entry.updated_at))
        || (a.index - b.index));
      return candidates.length ? candidates[candidates.length - 1].entry : null;
    }

    async function saveInspectorStudentName() {
      const st = stations.find(x => x.uid === inspectedUid);
      const input = document.getElementById("insp-student-name");
      if (!st || !input) return;
      const name = input.value.trim();
      if (!name) { addLog("alert", "Tên học sinh điểm danh đang trống, chưa lưu"); return; }
      st.student = name;
      let savedToServer = false;
      if (liveMode && !forceDemoPreview && st.machineId) {
        const epoch = roomSwitchEpoch;
        try {
          // Room must be known before filtering attendance rows;
          // startup normally loads it, this covers a very early click.
          if (!activeRoomId) await loadRooms();
          const data = await fetchJsonWithTimeout(
            `${API_BASE}/api/attendance?date=${encodeURIComponent(todayLocalDate())}&room=current`, 8000);
          // Switched rooms while fetching: the row set / station no
          // longer belongs to the room on screen, do not write.
          if (epoch !== roomSwitchEpoch) return;
          const entry = pickLatestAttendanceEntry(data.entries, st.machineId);
          if (entry && entry.id !== undefined) {
            await postApi(`/api/attendance/update?id=${encodeURIComponent(entry.id)}` +
              `&student_name=${encodeURIComponent(name)}&class_name=${encodeURIComponent(entry.class_name || "")}`);
            savedToServer = true;
          }
        } catch (err) {
          addLog("alert", `Đã sửa tên hiển thị cho ${stationNumberLabel(st)} nhưng chưa cập nhật được bản ghi điểm danh: ${err.message}`);
          renderGrid();
          return;
        }
      }
      addLog("info", savedToServer
        ? `Đã lưu tên điểm danh "${name}" cho ${stationNumberLabel(st)}`
        : (!liveMode || forceDemoPreview)
          ? `[Demo] Đã sửa tên hiển thị mẫu "${name}" cho ${stationNumberLabel(st)} (dữ liệu giả, không lưu điểm danh thật)`
          : `Đã sửa tên hiển thị "${name}" cho ${stationNumberLabel(st)} (chưa có bản ghi điểm danh hôm nay trên server)`);
      renderGrid();
    }

    function attendanceDateValue() {
      const input = document.getElementById("attendance-date");
      if (input && !input.value) input.value = todayLocalDate();
      return input ? input.value : todayLocalDate();
    }

    // Room scope of the attendance/activity panel: the current room
    // by default, every room only when the teacher picks it. The same
    // value goes to the list and CSV endpoints, so the exported file
    // always matches what is on screen.
    function attendanceRoomFilterValue() {
      const select = document.getElementById("attendance-room-filter");
      return select && select.value === "all" ? "all" : "current";
    }

    function openAttendancePanel() {
      attendanceDateValue();
      openOverlayPanel("attendance-panel");
      loadAttendancePanel();
    }

    function formatAttTime(value) {
      return String(value || "").replace("T", " ").slice(0, 19);
    }

    let activityLogEntries = [];
    function logKindLabel(kind) {
      const map = {"app-open":"Mở ứng dụng","app-close":"Tắt ứng dụng","tab-open":"Mở/đổi tab","violation":"Vi phạm","hand":"Giơ tay","hand-clear":"Đã tiếp nhận","power-shutdown":"Tắt máy","power-restart":"Khởi động lại","lock":"Khóa màn hình","unlock":"Mở khóa","checkin":"Điểm danh","collect":"Thu bài","connected":"Kết nối","disconnected":"Ngắt kết nối","internet-lock":"Khóa Internet","internet-unlock":"Mở Internet","usb-lock":"Khóa USB","usb-unlock":"Mở USB","rules":"Quy tắc khóa"};
      return map[kind] || kind || "";
    }
    function filteredActivityLog() {
      const machine = String((document.getElementById("log-filter-machine")||{}).value || "").trim().toLowerCase();
      const kind = String((document.getElementById("log-filter-kind")||{}).value || "").trim().toLowerCase();
      const q = String((document.getElementById("log-filter-q")||{}).value || "").trim().toLowerCase();
      return activityLogEntries.filter(e => {
        const m = `${e.machine_number||""} ${e.machine_id||""} ${e.student_name||""}`.toLowerCase();
        const k = String(e.kind||"").toLowerCase();
        const d = `${e.detail||""} ${logKindLabel(e.kind)}`.toLowerCase();
        return (!machine || m.includes(machine)) && (!kind || k.includes(kind)) && (!q || d.includes(q));
      });
    }
    function renderActivityLog() {
      const logBox = document.getElementById("activity-log-table");
      if (!logBox) return;
      const logEntries = filteredActivityLog();
      logBox.innerHTML = logEntries.length ? `<table class="att-table"><thead><tr>
          <th>Thời gian</th><th>Phòng</th><th>Máy</th><th>Học sinh</th><th>Loại</th><th>Chi tiết</th>
          </tr></thead><tbody>${logEntries.map(e => `<tr>
            <td>${escapeHtml(formatAttTime(e.at))}</td>
            <td>${escapeHtml(e.room || "")}</td>
            <td>${escapeHtml(e.machine_number || e.machine_id || "")}</td>
            <td>${escapeHtml(e.student_name || "")}</td>
            <td>${escapeHtml(logKindLabel(e.kind))}</td>
            <td>${escapeHtml(e.detail || "")}</td>
          </tr>`).join("")}</tbody></table>`
          : `<div class="panel-note">Không có nhật ký khớp bộ lọc. Chỉ hoạt động quan trọng mới được lưu; nhấp chuột/gõ phím không ghi.</div>`;
    }
    function openAppsPanel() {
      openOverlayPanel("apps-panel");
      renderAppsPanel();
    }
    function renderAppsPanel() {
      const box = document.getElementById("apps-table");
      const status = document.getElementById("apps-status");
      if (!box) return;
      const q = String((document.getElementById("apps-filter-q")||{}).value || "").trim().toLowerCase();
      const rows = (Array.isArray(stations) ? stations : [])
        .filter(st => st && st.status !== "offline")
        .map(st => {
          const apps = Array.isArray(st.runningApps) ? st.runningApps : [];
          return { st, apps };
        })
        .filter(({st, apps}) => !q || `${st.machine_number||""} ${st.id||""} ${st.student||""} ${st.user_name||""} ${st.appName||""} ${st.app||""} ${apps.join(" ")}`.toLowerCase().includes(q));
      if (status) status.textContent = `${(!liveMode || forceDemoPreview) ? "Demo · dữ liệu giả: " : ""}${rows.length} máy đang kết nối. Cột Đang dùng là cửa sổ phía trước; cột Đang mở liệt kê ứng dụng có cửa sổ trên máy.`;
      box.innerHTML = rows.length ? `<table class="att-table"><thead><tr>
          <th>Máy</th><th>Học sinh / User</th><th>Đang dùng</th><th>Tiêu đề cửa sổ</th><th>Ứng dụng đang mở</th>
          </tr></thead><tbody>${rows.map(({st, apps}) => `<tr>
            <td>${escapeHtml(st.machine_number || st.id || "")}</td>
            <td>${escapeHtml(st.student || st.user_name || "")}</td>
            <td><strong>${escapeHtml(st.appName || "")}</strong></td>
            <td>${escapeHtml(st.app || "")}</td>
            <td>${apps.length ? apps.map(a => `<span class="app-chip">${escapeHtml(a)}</span>`).join(" ") : "—"}</td>
          </tr>`).join("")}</tbody></table>`
          : `<div class="panel-note">${(!liveMode || forceDemoPreview) ? "Demo · dữ liệu giả: " : ""}Chưa có máy nào khớp bộ lọc hoặc chưa kết nối.</div>`;
    }

    async function loadAttendancePanel() {
      const date = attendanceDateValue();
      if (!liveMode || forceDemoPreview) {
        const attBox = document.getElementById("attendance-table");
        const logBox = document.getElementById("activity-log-table");
        const checked = stations.filter(s => s.status !== "offline" && !s.checkin_pending);
        const entries = checked.map(s => ({
          id: `demo-${s.machineId}`, room: "Phòng Tin học mẫu (Demo)", period: "Tiết 1 (sáng)",
          machine_number: s.machine_number, machine_id: s.machineId,
          student_name: String(s.student || "").replace(/ \(7A9\)$/, ""),
          class_name: "7A9", user_name: s.user_name,
          checked_at: `${date}T07:05:00`
        }));
        if (attBox) attBox.innerHTML = `<table class="att-table"><thead><tr>
          <th>Phòng</th><th>Tiết</th><th>Máy</th><th>Họ tên học sinh</th><th>Lớp</th><th>User máy</th><th>Giờ điểm danh</th><th></th>
          </tr></thead><tbody>${entries.map(e => `<tr>
            <td>${escapeHtml(e.room)}</td><td>${escapeHtml(e.period)}</td>
            <td>${escapeHtml(e.machine_number)}</td>
            <td><input type="text" data-att-field="student_name" data-att-id="${escapeHtml(e.id)}" value="${escapeHtml(e.student_name)}" title="Demo · dữ liệu giả: sửa tại chỗ, không lưu điểm danh thật" /></td>
            <td><input type="text" data-att-field="class_name" data-att-id="${escapeHtml(e.id)}" value="${escapeHtml(e.class_name)}" title="Demo · dữ liệu giả" style="min-width:56px" /></td>
            <td>${escapeHtml(e.user_name)}</td><td>${escapeHtml(formatAttTime(e.checked_at))}</td>
            <td><button class="panel-btn panel-btn-primary" data-action="attendance-save" data-id="${escapeHtml(e.id)}" title="Demo · dữ liệu giả: chỉ mô phỏng lưu tại chỗ">Lưu</button></td>
          </tr>`).join("")}</tbody></table>
          <div class="panel-note">Demo · dữ liệu giả: ${entries.length} máy mẫu đã điểm danh, ${stations.filter(s => s.checkin_pending).length} máy chờ điểm danh, ${stations.filter(s => s.status === "offline").length} máy mất kết nối. Không đọc/lưu điểm danh thật trong Demo.</div>`;
        const sampleKinds = [["app-open", "Mở Word (dữ liệu giả)"], ["app-close", "Tắt Excel (dữ liệu giả)"],
          ["tab-open", "Mở tab SGK Tin học 7 (dữ liệu giả)"], ["lock", "Khóa màn hình (dữ liệu giả)"],
          ["unlock", "Mở khóa (dữ liệu giả)"], ["checkin", "Điểm danh (dữ liệu giả)"],
          ["collect", "Thu bài (dữ liệu giả)"], ["connected", "Kết nối (dữ liệu giả)"],
          ["internet-lock", "Khóa Internet (dữ liệu giả)"], ["usb-lock", "Khóa USB (dữ liệu giả)"],
          ["rules", "Quy tắc khóa mặc định (dữ liệu giả)"]];
        activityLogEntries = [
          ...stations.filter(s => s.hand).map(s => ({ at: `${date}T07:20:00`, room: "Phòng mẫu", machine_number: s.machine_number, student_name: s.student, kind: "hand", detail: "Giơ tay (dữ liệu giả)" })),
          ...stations.filter(s => s.alert).map(s => ({ at: `${date}T07:22:00`, room: "Phòng mẫu", machine_number: s.machine_number, student_name: s.student, kind: "violation", detail: `Vi phạm ${s.violationsCount} lần (dữ liệu giả)` })),
          ...stations.filter(s => s.status === "offline").map(s => ({ at: `${date}T07:10:00`, room: "Phòng mẫu", machine_number: s.machine_number, student_name: "", kind: "disconnected", detail: "Mất kết nối (dữ liệu giả)" })),
          ...sampleKinds.map(([kind, detail], i) => {
            const s = stations[i % stations.length] || {};
            return { at: `${date}T07:${String(25 + i).padStart(2, "0")}:00`, room: "Phòng mẫu",
              machine_number: s.machine_number || "", student_name: s.student || "", kind, detail };
          })
        ];
        renderActivityLog();
        setPanelStatus("attendance-status",
          `Demo · dữ liệu giả · Ngày ${date}: ${entries.length} bản ghi điểm danh mẫu, ${activityLogEntries.length} dòng nhật ký mẫu. Quay lại Live Server để xem/lưu thật.`, "error");
        return;
      }
      const roomFilter = attendanceRoomFilterValue();
      const attBox = document.getElementById("attendance-table");
      const logBox = document.getElementById("activity-log-table");
      setPanelStatus("attendance-status", `Đang tải điểm danh và nhật ký ngày ${date}...`, "ok");
      try {
        const [att, log] = await Promise.all([
          fetchJsonWithTimeout(`${API_BASE}/api/attendance?date=${encodeURIComponent(date)}&room=${roomFilter}`, 8000),
          fetchJsonWithTimeout(`${API_BASE}/api/activity-log?date=${encodeURIComponent(date)}&room=${roomFilter}`, 8000)
        ]);
        const entries = Array.isArray(att.entries) ? att.entries : [];
        attBox.innerHTML = entries.length ? `<table class="att-table"><thead><tr>
          <th>Phòng</th><th>Tiết</th><th>Máy</th><th>Họ tên học sinh</th><th>Lớp</th><th>User máy</th><th>Giờ điểm danh</th><th></th>
          </tr></thead><tbody>${entries.map(e => `<tr>
            <td>${escapeHtml(e.room || "")}</td>
            <td>${escapeHtml(e.period ?? "")}</td>
            <td>${escapeHtml(e.machine_number || e.machine_id || "")}</td>
            <td><input type="text" data-att-field="student_name" data-att-id="${escapeHtml(e.id)}" value="${escapeHtml(e.student_name || "")}" title="Sửa họ tên học sinh của bản ghi điểm danh này" /></td>
            <td><input type="text" data-att-field="class_name" data-att-id="${escapeHtml(e.id)}" value="${escapeHtml(e.class_name || "")}" title="Sửa lớp của bản ghi điểm danh này" style="min-width:56px" /></td>
            <td>${escapeHtml(e.user_name || "")}</td>
            <td>${escapeHtml(formatAttTime(e.checked_at))}</td>
            <td><button class="panel-btn panel-btn-primary" data-action="attendance-save" data-id="${escapeHtml(e.id)}" title="Lưu họ tên và lớp đã sửa cho bản ghi điểm danh này">Lưu</button></td>
          </tr>`).join("")}</tbody></table>`
          : `<div class="panel-note">Chưa có bản ghi điểm danh nào ngày ${escapeHtml(date)}${roomFilter === "all" ? " ở mọi phòng" : " ở phòng hiện tại"}.</div>`;
        activityLogEntries = Array.isArray(log.entries) ? log.entries : [];
        renderActivityLog();
        const logEntries = activityLogEntries;
        const roomScope = att.room_filter && att.room_filter !== "all"
          ? `phòng ${att.room_filter}` : "tất cả các phòng";
        setPanelStatus("attendance-status",
          `Ngày ${date} · ${roomScope}: ${entries.length} bản ghi điểm danh, ${logEntries.length} dòng nhật ký.`, "ok");
      } catch (err) {
        attBox.innerHTML = `<div class="panel-note">Chưa tải được bảng điểm danh.</div>`;
        logBox.innerHTML = `<div class="panel-note">Chưa tải được nhật ký hoạt động.</div>`;
        setPanelStatus("attendance-status",
          `Không tải được điểm danh/nhật ký ngày ${date}: ${err.message}. Kiểm tra Server LAN rồi bấm Làm mới.`, "error");
      }
    }

    async function saveAttendanceEntry(id) {
      if (!liveMode || forceDemoPreview) {
        const nameInput = document.querySelector(`[data-att-field="student_name"][data-att-id="${CSS.escape(id)}"]`);
        const classInput = document.querySelector(`[data-att-field="class_name"][data-att-id="${CSS.escape(id)}"]`);
        const machineId = String(id).replace(/^demo-/, "");
        const st = stations.find(s => s.machineId === machineId);
        if (st && nameInput) {
          const cls = classInput ? classInput.value.trim() : "7A9";
          st.student = `${nameInput.value.trim()}${cls ? ` (${cls})` : ""}`;
        }
        setPanelStatus("attendance-status",
          "Demo · dữ liệu giả: đã sửa trên bảng mẫu tại chỗ, không lưu điểm danh thật. Quay lại Live Server để lưu thật.", "error");
        addLog("info", "[Demo] Sửa điểm danh mẫu tại chỗ — không lưu điểm danh thật");
        renderGrid();
        return;
      }
      const nameInput = document.querySelector(`[data-att-field="student_name"][data-att-id="${CSS.escape(id)}"]`);
      const classInput = document.querySelector(`[data-att-field="class_name"][data-att-id="${CSS.escape(id)}"]`);
      if (!nameInput || !classInput) return;
      try {
        await postApi(`/api/attendance/update?id=${encodeURIComponent(id)}` +
          `&student_name=${encodeURIComponent(nameInput.value.trim())}` +
          `&class_name=${encodeURIComponent(classInput.value.trim())}`);
        setPanelStatus("attendance-status", "Đã lưu sửa điểm danh, đang tải lại bảng...", "ok");
        await loadAttendancePanel();
      } catch (err) {
        setPanelStatus("attendance-status", `Không lưu được sửa điểm danh: ${err.message}`, "error");
      }
    }

    async function exportAttendanceCsv(kind) {
      if (!liveMode || forceDemoPreview) {
        setPanelStatus("attendance-status",
          "Demo · dữ liệu giả: không xuất CSV điểm danh/nhật ký thật trong Demo. Quay lại Live Server rồi xuất.", "error");
        return;
      }
      const date = attendanceDateValue();
      const roomFilter = attendanceRoomFilterValue();
      const isAtt = kind === "attendance";
      try {
        const res = await fetch(
          `${API_BASE}/api/${isAtt ? "attendance" : "activity-log"}/export?date=${encodeURIComponent(date)}&room=${roomFilter}${isAtt ? "" : `&machine=${encodeURIComponent(String((document.getElementById("log-filter-machine")||{}).value||""))}&kind=${encodeURIComponent(String((document.getElementById("log-filter-kind")||{}).value||""))}&q=${encodeURIComponent(String((document.getElementById("log-filter-q")||{}).value||""))}`}`,
          { headers: authHeaders(), cache: "no-store" });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = `${isAtt ? "diem-danh" : "nhat-ky"}-${date}.csv`;
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 4000);
        setPanelStatus("attendance-status",
          `Đã tải CSV ${isAtt ? "điểm danh" : "nhật ký"} ngày ${date}.`, "ok");
      } catch (err) {
        setPanelStatus("attendance-status",
          `Không xuất được CSV ${isAtt ? "điểm danh" : "nhật ký"} ngày ${date}: ${err.message}`, "error");
      }
    }

    // === Rubber-band multi-select: drag on empty grid area (or across cards)
    // to khoanh-chon many machines. Plain click still selects one machine,
    // Ctrl+click / Ctrl+drag adds to the current selection. Dragging never
    // triggers card buttons/checkboxes: interactive targets are excluded
    // and the click after a real drag is suppressed. ===
    let suppressNextGridClick = false;
    function bindRubberBandSelection() {
      const root = document.getElementById("pc-grid-root");
      if (!root || root.dataset.rubberBound) return;
      root.dataset.rubberBound = "1";
      let band = document.getElementById("rubber-band");
      if (!band) {
        band = document.createElement("div");
        band.id = "rubber-band";
        document.body.appendChild(band);
      }
      let drag = null;
      root.addEventListener("pointerdown", (ev) => {
        if (ev.button !== 0 || editLayoutMode) return;
        if (ev.target.closest("button, input, select, textarea, a, [data-edit-bar], [data-machine-number-editor]")) return;
        drag = {
          startX: ev.clientX, startY: ev.clientY,
          additive: !!(ev.ctrlKey || ev.metaKey),
          base: new Set(selectedUids), moved: false
        };
        ev.preventDefault(); // no text selection / image drag while khoanh-chon
      });
      window.addEventListener("pointermove", (ev) => {
        if (!drag) return;
        const x1 = Math.min(drag.startX, ev.clientX), x2 = Math.max(drag.startX, ev.clientX);
        const y1 = Math.min(drag.startY, ev.clientY), y2 = Math.max(drag.startY, ev.clientY);
        if (!drag.moved && (x2 - x1 > 6 || y2 - y1 > 6)) drag.moved = true;
        if (!drag.moved) return;
        band.style.display = "block";
        band.style.left = x1 + "px"; band.style.top = y1 + "px";
        band.style.width = (x2 - x1) + "px"; band.style.height = (y2 - y1) + "px";
        root.querySelectorAll("[data-card-uid]").forEach(card => {
          const r = card.getBoundingClientRect();
          const hit = r.left < x2 && r.right > x1 && r.top < y2 && r.bottom > y1;
          card.classList.toggle("rubber-hit", hit);
        });
      });
      window.addEventListener("pointerup", (ev) => {
        if (!drag) return;
        const finished = drag;
        drag = null;
        band.style.display = "none";
        const hitUids = Array.from(root.querySelectorAll(".pc-card.rubber-hit"))
          .map(card => card.dataset.cardUid);
        root.querySelectorAll(".rubber-hit").forEach(card => card.classList.remove("rubber-hit"));
        if (!finished.moved) return; // plain click: delegated handler selects
        suppressNextGridClick = true;
        setTimeout(() => { suppressNextGridClick = false; }, 350);
        selectedUids = finished.additive
          ? new Set([...finished.base, ...hitUids])
          : new Set(hitUids);
        selectAllExplicit = false;
        const first = stations.find(st => selectedUids.has(st.uid));
        if (first) { inspectedUid = first.uid; inspectedId = first.id; lastClickedUid = first.uid; }
        renderGrid();
      });
    }

    // --- Event delegation: machine data travels in data-* attributes and is
    // read back via dataset, never interpolated into inline handler code. ---
