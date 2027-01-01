    // === LỊCH PHÒNG MÁY (Mốc 3) ===
    // Bảng tuần thứ 2-thứ 7, sáng 5 tiết + chiều 5 tiết, lọc theo
    // phòng, chuỗi lặp theo học kỳ. Xóa một buổi chỉ xóa ngày đó,
    // các tuần còn lại giữ nguyên; xóa cả chuỗi có xác nhận riêng.
    // Điện thoại LAN chỉ xem (server chặn POST lịch từ mobile).
    let scheduleState = { rooms: [], entries: [], occurrences: [], weekStart: "", roomId: "", roomName: "" };
    let demoScheduleCache = null;
    let scheduleBusy = false;

    function setScheduleStatus(text, isError = false) {
      const el = document.getElementById("schedule-status");
      if (!el) return;
      el.textContent = text || "";
      el.classList.toggle("schedule-error", !!isError);
    }

    function scheduleMondayOf(dateStr) {
      const d = dateStr ? new Date(dateStr + "T00:00:00") : new Date();
      if (Number.isNaN(d.getTime())) return todayLocalDate();
      const day = d.getDay(); // 0 CN, 1 T2 .. 6 T7
      const diff = day === 0 ? 1 : 1 - day;
      d.setDate(d.getDate() + diff);
      const pad = n => String(n).padStart(2, "0");
      return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
    }

    function scheduleShiftWeek(days) {
      const input = document.getElementById("schedule-week");
      const base = (input && input.value) || scheduleState.weekStart || todayLocalDate();
      const d = new Date(scheduleMondayOf(base) + "T00:00:00");
      d.setDate(d.getDate() + days);
      const pad = n => String(n).padStart(2, "0");
      const value = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
      if (input) input.value = value;
      loadRoomSchedule();
    }

    function toggleSchedulePanel() {
      const panel = document.getElementById("schedule-panel");
      if (!panel) return;
      const willOpen = panel.classList.contains("hidden");
      if (willOpen) {
        closeAllPopups("schedule-panel");
        const week = document.getElementById("schedule-week");
        if (week && !week.value) week.value = scheduleMondayOf(todayLocalDate());
        const start = document.getElementById("schedule-semester-start");
        const end = document.getElementById("schedule-semester-end");
        if (start && !start.value) start.value = scheduleMondayOf(todayLocalDate());
        if (end && !end.value) {
          const d = new Date(scheduleMondayOf(todayLocalDate()) + "T00:00:00");
          d.setDate(d.getDate() + 17 * 7 + 5); // khoảng 18 tuần học kỳ
          const pad = n => String(n).padStart(2, "0");
          end.value = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
        }
      }
      panel.classList.toggle("hidden", !willOpen);
      if (willOpen) loadRoomSchedule();
    }

    async function scheduleRequest(path, body = null) {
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
      if (!res.ok || data.ok === false) throw new Error(data.error || `HTTP ${res.status}`);
      return data;
    }

    function demoScheduleState() {
      const weekInput = document.getElementById("schedule-week");
      const weekStart = scheduleMondayOf((weekInput && weekInput.value) || todayLocalDate());
      const mk = (id, weekday, session, period, className, subject) => {
        const d = new Date(weekStart + "T00:00:00");
        d.setDate(d.getDate() + (weekday - 2));
        const pad = n => String(n).padStart(2, "0");
        return { entry_id: id, weekday, session, period, class_name: className,
          subject, teacher: "Giáo viên mẫu", room_name: "Phòng Tin học mẫu (Demo)",
          note: "Lịch mẫu · dữ liệu giả",
          date: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` };
      };
      const occurrences = [
        mk("demo-lich-1", 2, "morning", 1, "7A9", "Tin học"),
        mk("demo-lich-2", 3, "morning", 2, "8A12", "Tin học"),
        mk("demo-lich-3", 4, "afternoon", 1, "6A5", "Tin học"),
        mk("demo-lich-4", 6, "morning", 3, "9A10", "Tin học")
      ];
      return { rooms: [{ id: "demo-phong-tin", name: "Phòng Tin học mẫu (Demo)", active: true }],
        entries: occurrences.map(o => ({ id: o.entry_id })), occurrences,
        weekStart, roomId: "demo-phong-tin", roomName: "Phòng Tin học mẫu (Demo)" };
    }
    async function loadRoomSchedule() {
      if (!liveMode || forceDemoPreview) {
        const weekInput = document.getElementById("schedule-week");
        const wantedWeek = scheduleMondayOf((weekInput && weekInput.value) || todayLocalDate());
        if (!demoScheduleCache) {
          demoScheduleCache = demoScheduleState();
        } else if (demoScheduleCache.weekStart !== wantedWeek) {
          const deltaDays = Math.round((new Date(wantedWeek + "T00:00:00")
            - new Date(demoScheduleCache.weekStart + "T00:00:00")) / 86400000);
          demoScheduleCache.occurrences.forEach(o => {
            const d = new Date(o.date + "T00:00:00");
            d.setDate(d.getDate() + deltaDays);
            const pad = n => String(n).padStart(2, "0");
            o.date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
          });
          demoScheduleCache.weekStart = wantedWeek;
        }
        scheduleState = demoScheduleCache;
        setScheduleStatus("Demo · dữ liệu giả: lịch phòng mẫu để xem giao diện; xếp/xóa lịch trong Demo chỉ mô phỏng tại chỗ, không lưu lịch thật.", true);
        renderRoomSchedule();
        return;
      }
      const roomSel = document.getElementById("schedule-room-filter");
      const weekInput = document.getElementById("schedule-week");
      const params = new URLSearchParams();
      if (roomSel && roomSel.value) params.set("room_id", roomSel.value);
      if (weekInput && weekInput.value) params.set("week_start", weekInput.value);
      try {
        const data = await scheduleRequest(`/api/room-schedule?${params.toString()}`);
        scheduleState = {
          rooms: Array.isArray(data.rooms) ? data.rooms : [],
          entries: Array.isArray(data.entries) ? data.entries : [],
          occurrences: Array.isArray(data.occurrences) ? data.occurrences : [],
          weekStart: data.week_start || "",
          roomId: data.room_id || "",
          roomName: data.room_name || "",
        };
        if (weekInput && scheduleState.weekStart) weekInput.value = scheduleState.weekStart;
        setScheduleStatus("");
        renderRoomSchedule();
      } catch (err) {
        setScheduleStatus(err.message || String(err), true);
      }
    }

    function scheduleDateLabel(dateStr) {
      const parts = String(dateStr || "").split("-");
      return parts.length === 3 ? `${parts[2]}/${parts[1]}` : dateStr;
    }

    function renderRoomSchedule() {
      const roomSel = document.getElementById("schedule-room-filter");
      const formRoomSel = document.getElementById("schedule-form-room");
      const rooms = scheduleState.rooms.length ? scheduleState.rooms
        : roomsState.map(r => ({ id: r.id, name: r.name, active: r.active }));
      if (roomSel) {
        const current = roomSel.value;
        roomSel.innerHTML = `<option value="all">Tất cả các phòng</option>` + rooms.map(r =>
          `<option value="${escapeHtml(r.id)}">${escapeHtml(r.name)}${r.active ? " (đang dùng)" : ""}</option>`).join("");
        roomSel.value = current && [...roomSel.options].some(o => o.value === current)
          ? current
          : (scheduleState.roomId || (rooms.find(r => r.active) || {}).id || "all");
      }
      if (formRoomSel) {
        const current = formRoomSel.value;
        formRoomSel.innerHTML = rooms.map(r =>
          `<option value="${escapeHtml(r.id)}">${escapeHtml(r.name)}${r.active ? " (đang dùng)" : ""}</option>`).join("");
        formRoomSel.value = current && [...formRoomSel.options].some(o => o.value === current)
          ? current
          : ((rooms.find(r => r.active) || {}).id || "");
      }
      const title = document.getElementById("schedule-week-title");
      if (title) {
        title.textContent = scheduleState.weekStart
          ? `Tuần từ thứ 2 ${scheduleDateLabel(scheduleState.weekStart)} · ${scheduleState.roomName || ""}`
          : "Lịch tuần";
      }
      const grid = document.getElementById("schedule-grid");
      if (!grid) return;
      const bySlot = new Map();
      scheduleState.occurrences.forEach(o => {
        bySlot.set(`${o.weekday}|${o.session}|${o.period}`, o);
      });
      const days = [2, 3, 4, 5, 6, 7];
      const dayDates = days.map(wd => {
        if (!scheduleState.weekStart) return "";
        const d = new Date(scheduleState.weekStart + "T00:00:00");
        d.setDate(d.getDate() + (wd - 2));
        const pad = n => String(n).padStart(2, "0");
        return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
      });
      let html = `<table class="schedule-table"><thead><tr><th>Buổi / Tiết</th>` +
        days.map((wd, i) => `<th>Thứ ${wd}<br><span>${scheduleDateLabel(dayDates[i])}</span></th>`).join("") +
        `</tr></thead><tbody>`;
      [["morning", "Sáng"], ["afternoon", "Chiều"]].forEach(([session, label]) => {
        for (let period = 1; period <= 5; period++) {
          html += `<tr><th>${label} · Tiết ${period}</th>`;
          days.forEach(wd => {
            const occ = bySlot.get(`${wd}|${session}|${period}`);
            if (!occ) {
              html += `<td class="schedule-empty"><button type="button" class="schedule-add-cell" title="Xếp lịch thứ ${wd} tiết ${period} ${label.toLowerCase()}" onclick="prefillScheduleForm(${wd},'${session}',${period})">+</button></td>`;
            } else {
              html += `<td class="schedule-filled">
                <strong>${escapeHtml(occ.class_name)}</strong>
                ${occ.subject ? `<div>${escapeHtml(occ.subject)}</div>` : ""}
                ${occ.teacher ? `<div class="schedule-sub">${escapeHtml(occ.teacher)}</div>` : ""}
                ${scheduleState.roomName === "Tất cả các phòng" ? `<div class="schedule-sub">${escapeHtml(occ.room_name)}</div>` : ""}
                ${occ.note ? `<div class="schedule-sub">${escapeHtml(occ.note)}</div>` : ""}
                <div class="schedule-cell-actions">
                  <button type="button" title="Xóa riêng buổi ngày ${escapeHtml(occ.date)}, các tuần còn lại giữ nguyên" onclick="deleteScheduleOccurrence(decodeURIComponent('${encodeInlineArg(occ.entry_id)}'),decodeURIComponent('${encodeInlineArg(occ.date)}'),decodeURIComponent('${encodeInlineArg(occ.class_name)}'))">Xóa buổi này</button>
                  <button type="button" title="Xóa toàn bộ chuỗi lịch lặp của lớp ${escapeHtml(occ.class_name)} trong học kỳ" onclick="deleteScheduleSeries(decodeURIComponent('${encodeInlineArg(occ.entry_id)}'),decodeURIComponent('${encodeInlineArg(occ.class_name)}'))">Xóa cả chuỗi</button>
                </div>
              </td>`;
            }
          });
          html += `</tr>`;
        }
      });
      html += `</tbody></table>`;
      if (!scheduleState.entries.length) {
        html += `<p class="panel-note">Chưa có lịch nào cho phòng này. Thầy bấm dấu + ở ô trống hoặc điền biểu mẫu bên dưới để xếp lịch lặp theo học kỳ.</p>`;
      }
      grid.innerHTML = html;
      const form = document.getElementById("schedule-form");
      if (form) form.classList.toggle("hidden", IS_MOBILE_LAN);
    }

    function prefillScheduleForm(weekday, session, period) {
      if (IS_MOBILE_LAN) {
        setScheduleStatus("Điện thoại chỉ xem lịch. Thầy xếp lịch trên máy giáo viên giúp em.", true);
        return;
      }
      const wd = document.getElementById("schedule-weekday");
      const ss = document.getElementById("schedule-session");
      const pr = document.getElementById("schedule-period");
      if (wd) wd.value = String(weekday);
      if (ss) ss.value = session;
      if (pr) pr.value = String(period);
      const cls = document.getElementById("schedule-class");
      if (cls) cls.focus();
      setScheduleStatus(`${(!liveMode || forceDemoPreview) ? "[Demo] " : ""}Đã chọn thứ ${weekday}, tiết ${period} ${session === "afternoon" ? "chiều" : "sáng"}. Thầy nhập lớp rồi bấm Xếp lịch.`);
    }

    async function createRoomSchedule() {
      if (scheduleBusy) return;
      const val = id => (document.getElementById(id) || {}).value || "";
      const body = {
        room_id: val("schedule-form-room"),
        weekday: Number(val("schedule-weekday")),
        session: val("schedule-session"),
        period: Number(val("schedule-period")),
        class_name: val("schedule-class").trim(),
        subject: val("schedule-subject").trim(),
        teacher: val("schedule-teacher").trim(),
        note: val("schedule-note").trim(),
        semester_start: val("schedule-semester-start"),
        semester_end: val("schedule-semester-end"),
      };
      if (!body.class_name) {
        setScheduleStatus("Thầy nhập lớp học cho buổi này giúp em, ví dụ: 7A9.", true);
        return;
      }
      if (!liveMode || forceDemoPreview) {
        const weekStart = scheduleState.weekStart || scheduleMondayOf(todayLocalDate());
        const d = new Date(weekStart + "T00:00:00");
        d.setDate(d.getDate() + (body.weekday - 2));
        const pad = n => String(n).padStart(2, "0");
        const occ = { entry_id: `demo-lich-${Date.now()}`, weekday: body.weekday,
          session: body.session, period: body.period, class_name: body.class_name,
          subject: body.subject, teacher: body.teacher, note: body.note || "Lịch mẫu · dữ liệu giả",
          room_name: "Phòng Tin học mẫu (Demo)",
          date: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` };
        if (scheduleState.occurrences.some(o => o.weekday === occ.weekday && o.session === occ.session && o.period === occ.period)) {
          setScheduleStatus("[Demo] Ô lịch mẫu đã có lớp; lịch thật cũng chặn xếp trùng. Thầy xóa buổi cũ hoặc chọn ô khác.", true);
          return;
        }
        scheduleState.occurrences.push(occ);
        scheduleState.entries.push({ id: occ.entry_id });
        renderRoomSchedule();
        setScheduleStatus(`[Demo] Đã xếp lịch mẫu lớp ${body.class_name} (dữ liệu giả, không lưu lịch thật).`);
        addLog("info", `[Demo] Xếp lịch mẫu lớp ${body.class_name} — chỉ mô phỏng, không lưu lịch thật`);
        return;
      }
      scheduleBusy = true;
      try {
        const data = await scheduleRequest("/api/room-schedule", body);
        setScheduleStatus(data.message || "Đã xếp lịch.");
        addLog("info", data.message || "Đã xếp lịch phòng");
        const cls = document.getElementById("schedule-class");
        if (cls) cls.value = "";
        await loadRoomSchedule();
      } catch (err) {
        setScheduleStatus(err.message || String(err), true);
      } finally {
        scheduleBusy = false;
      }
    }

    async function deleteScheduleOccurrence(entryId, date, className) {
      if (!liveMode || forceDemoPreview) {
        const ok = await showConfirmModal({ title: "Xóa một buổi trong chuỗi lặp", message: `Xóa riêng buổi ngày ${date} của lớp ${className}? Các tuần còn lại vẫn giữ nguyên.`, confirmText: "Xóa buổi này", danger: true });
        if (!ok) return;
        scheduleState.occurrences = scheduleState.occurrences.filter(o => o.entry_id !== entryId);
        scheduleState.entries = scheduleState.entries.filter(e => e.id !== entryId);
        renderRoomSchedule();
        setScheduleStatus(`[Demo] Đã xóa buổi lịch mẫu lớp ${className} (dữ liệu giả, không xóa lịch thật).`);
        return;
      }
      if (IS_MOBILE_LAN) {
        setScheduleStatus("Điện thoại chỉ xem lịch. Thầy xóa lịch trên máy giáo viên giúp em.", true);
        return;
      }
      const ok = await showConfirmModal({
        title: "Xóa một buổi trong chuỗi lặp",
        message: `Xóa riêng buổi ngày ${date} của lớp ${className}? Các tuần còn lại trong học kỳ vẫn giữ nguyên.`,
        confirmText: "Xóa buổi này",
        danger: true,
      });
      if (!ok) return;
      try {
        const data = await scheduleRequest(`/api/room-schedule/${encodeURIComponent(entryId)}/delete-occurrence`, { date, confirm: true });
        setScheduleStatus(data.message || "Đã xóa buổi học.");
        await loadRoomSchedule();
      } catch (err) {
        setScheduleStatus(err.message || String(err), true);
      }
    }

    async function deleteScheduleSeries(entryId, className) {
      if (!liveMode || forceDemoPreview) {
        const ok = await showConfirmModal({ title: "Xóa toàn bộ chuỗi lịch", message: `Xóa toàn bộ lịch lặp hằng tuần của lớp ${className} trong học kỳ?`, confirmText: "Xóa cả chuỗi", danger: true });
        if (!ok) return;
        scheduleState.occurrences = scheduleState.occurrences.filter(o => o.entry_id !== entryId);
        scheduleState.entries = scheduleState.entries.filter(e => e.id !== entryId);
        renderRoomSchedule();
        setScheduleStatus(`[Demo] Đã xóa chuỗi lịch mẫu lớp ${className} (dữ liệu giả, không xóa lịch thật).`);
        return;
      }
      if (IS_MOBILE_LAN) {
        setScheduleStatus("Điện thoại chỉ xem lịch. Thầy xóa lịch trên máy giáo viên giúp em.", true);
        return;
      }
      const ok = await showConfirmModal({
        title: "Xóa toàn bộ chuỗi lịch",
        message: `Xóa toàn bộ lịch lặp hằng tuần của lớp ${className} trong học kỳ? Muốn chỉ nghỉ một tuần, thầy bấm Xóa buổi này thay vì xóa cả chuỗi.`,
        confirmText: "Xóa cả chuỗi",
        danger: true,
      });
      if (!ok) return;
      try {
        const data = await scheduleRequest(`/api/room-schedule/${encodeURIComponent(entryId)}/delete`, { confirm: true });
        setScheduleStatus(data.message || "Đã xóa chuỗi lịch.");
        await loadRoomSchedule();
      } catch (err) {
        setScheduleStatus(err.message || String(err), true);
      }
    }
