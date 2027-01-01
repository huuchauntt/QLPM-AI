    // === RIGHT-CLICK CONTEXT MENUS (grid) ===
    // Right-click a student card -> menu for THAT machine (it becomes the
    // only selection first, so every scoped command below targets just it).
    // Right-click empty grid area -> whole-room menu (scoped commands clear
    // any subset selection first, so they really apply to the whole room).
    // Every item reuses an existing command/panel function; no new actions.
    // The menu carries .menu-panel so the existing one-menu-at-a-time rule
    // (closeAllMenus/closeAllPopups) and hover-preview blocking apply to it:
    // opening any other menu/panel/modal closes this one.
    let ctxMenuEl = null;
    let ctxMenuUid = ""; // card uid, or "" for the whole-room menu

    function ctxMenuStyleOnce() {
      if (document.getElementById("ctx-menu-style")) return;
      const style = document.createElement("style");
      style.id = "ctx-menu-style";
      style.textContent = [
        "#ctx-menu{position:fixed;z-index:110;min-width:240px;",
        "max-width:min(284px,94vw);max-height:calc(100dvh - 8px);overflow-y:auto;padding:4px}",
        "#ctx-menu .ctx-head{padding:4px 8px 5px;border-bottom:1px solid #e2eef1;margin-bottom:3px}",
        "#ctx-menu .ctx-title{font-size:12.5px;font-weight:800;color:#0f4c5c;",
        "white-space:nowrap;overflow:hidden;text-overflow:ellipsis}",
        "#ctx-menu .ctx-hint{font-size:11px;color:#64748b;line-height:1.3;",
        "white-space:nowrap;overflow:hidden;text-overflow:ellipsis}",
        "#ctx-menu .menu-item{min-height:29px;padding:4px 8px;font-size:12.5px;white-space:nowrap}",
        "#ctx-menu .menu-item:disabled{opacity:.45;cursor:default}",
        "#ctx-menu .menu-item:focus-visible{outline:2px solid #157a94;outline-offset:-2px}",
        "#ctx-menu .ctx-pair{display:flex;gap:2px}",
        "#ctx-menu .ctx-pair .menu-item{flex:1 1 0;min-width:0}",
      ].join("");
      document.head.appendChild(style);
    }

    function ctxMenuElement() {
      if (ctxMenuEl) return ctxMenuEl;
      ctxMenuStyleOnce();
      ctxMenuEl = document.createElement("div");
      ctxMenuEl.id = "ctx-menu";
      ctxMenuEl.className = "menu-panel ctx-menu hidden";
      ctxMenuEl.setAttribute("role", "menu");
      ctxMenuEl.setAttribute("aria-label", "Menu chuột phải");
      ctxMenuEl.addEventListener("click", (ev) => {
        const btn = ev.target.closest ? ev.target.closest("[data-ctx-idx]") : null;
        ev.stopPropagation();
        if (!btn || btn.disabled) return;
        const run = ctxMenuActions[Number(btn.dataset.ctxIdx)];
        closeCtxMenu();
        if (typeof run === "function") run();
      });
      ctxMenuEl.addEventListener("keydown", (ev) => {
        if (ev.key === "Tab" || ev.key === "Escape") { ev.preventDefault(); closeCtxMenu(); return; }
        if (ev.key !== "ArrowDown" && ev.key !== "ArrowUp"
            && ev.key !== "Home" && ev.key !== "End") return;
        const items = Array.from(ctxMenuEl.querySelectorAll(".menu-item:not(:disabled)"));
        if (!items.length) return;
        ev.preventDefault();
        const at = items.indexOf(document.activeElement);
        const next = ev.key === "Home" ? items[0]
          : ev.key === "End" ? items[items.length - 1]
          : items[(at + (ev.key === "ArrowDown" ? 1 : -1) + items.length) % items.length];
        if (next) next.focus({ preventScroll: true });
      });
      document.body.appendChild(ctxMenuEl);
      return ctxMenuEl;
    }

    let ctxMenuActions = [];

    function closeCtxMenu() {
      if (ctxMenuEl) ctxMenuEl.classList.add("hidden");
      ctxMenuUid = "";
      ctxMenuActions = [];
    }

    function ctxMenuIsOpen() {
      return !!(ctxMenuEl && !ctxMenuEl.classList.contains("hidden"));
    }

    // Item: { label, icon, title, disabled, danger, primary, run }
    // Row:  item | { sep:true } | { pair:[item, item] }
    function ctxItemButton(item) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "menu-item" + (item.danger ? " danger" : item.primary ? " primary" : "");
      btn.setAttribute("role", "menuitem");
      btn.disabled = !!item.disabled;
      if (item.title) btn.title = item.title;
      btn.dataset.ctxIdx = String(ctxMenuActions.length);
      ctxMenuActions.push(item.run);
      btn.innerHTML = icon(item.icon || "check", "ic-sm");
      btn.appendChild(document.createTextNode(item.label));
      return btn;
    }

    function openCtxMenu(x, y, title, hint, rows) {
      const menu = ctxMenuElement();
      if (typeof closeAllMenus === "function") closeAllMenus("ctx-menu");
      if (typeof hideHoverPreview === "function") hideHoverPreview();
      ctxMenuActions = [];
      menu.textContent = "";
      const head = document.createElement("div");
      head.className = "ctx-head";
      const titleEl = document.createElement("div");
      titleEl.className = "ctx-title";
      const demo = !liveMode || forceDemoPreview;
      titleEl.textContent = demo ? `[Demo] ${title}` : title;
      titleEl.title = demo ? `Demo · dữ liệu giả · ${title}` : title;
      head.appendChild(titleEl);
      if (hint) {
        const hintEl = document.createElement("div");
        hintEl.className = "ctx-hint";
        hintEl.textContent = demo ? `Dữ liệu giả · ${hint}` : hint;
        hintEl.title = hintEl.textContent;
        head.appendChild(hintEl);
      }
      menu.appendChild(head);
      rows.forEach((row) => {
        if (row.sep) {
          const sep = document.createElement("div");
          sep.className = "menu-sep";
          menu.appendChild(sep);
        } else if (row.pair) {
          const pair = document.createElement("div");
          pair.className = "ctx-pair";
          row.pair.forEach((item) => pair.appendChild(ctxItemButton(item)));
          menu.appendChild(pair);
        } else {
          menu.appendChild(ctxItemButton(row));
        }
      });
      menu.classList.remove("hidden");
      // Keep the whole menu on screen: flip left/up near the edges.
      const w = menu.offsetWidth;
      const h = menu.offsetHeight;
      let left = x;
      let top = y;
      if (left + w > window.innerWidth - 4) left = Math.max(4, x - w);
      if (top + h > window.innerHeight - 4) top = Math.max(4, y - h);
      menu.style.left = `${Math.min(left, Math.max(4, window.innerWidth - w - 4))}px`;
      menu.style.top = `${Math.min(top, Math.max(4, window.innerHeight - h - 4))}px`;
      const first = menu.querySelector(".menu-item:not(:disabled)");
      if (first) first.focus({ preventScroll: true });
    }

    // Whole-room scoped command: a subset selection would narrow it, so
    // clear it first (no selection / select-all already means whole room).
    function ctxRoomRun(fn) {
      return () => {
        if (selectedUids.size > 0 && !selectAllExplicit) clearSelection();
        fn();
      };
    }

    // Card scoped command: re-assert this machine as the only selection
    // (it already is from the right-click, unless selection changed while
    // the menu was open).
    function ctxCardRun(uid, fn) {
      return () => {
        if (!(selectedUids.size === 1 && selectedUids.has(uid))) {
          selectOnlyStation(uid);
        }
        fn();
      };
    }

    function openRoomCtxMenu(x, y) {
      ctxMenuUid = "";
      const online = stations.filter(s => s.status !== "offline");
      const allSelected = selectAllExplicit
        || (online.length > 0 && selectedUids.size === online.length);
      const subset = selectedUids.size > 0 && !selectAllExplicit;
      const noOnline = online.length === 0;
      const examCaution = typeof examGuardBlockingSessions === "function"
        && examGuardBlockingSessions().length > 0;
      openCtxMenu(x, y,
        `Cả phòng · ${online.length} máy trực tuyến`,
        (subset ? `Đang chọn ${selectedUids.size} máy — lệnh dưới áp dụng cả phòng. ` : "")
          + (examCaution ? "Đang có ca kiểm tra: lệnh cả phòng tự bỏ qua máy thuộc ca." : ""),
        [
          { label: allSelected ? "Bỏ chọn tất cả" : "Chọn tất cả máy trực tuyến",
            icon: "check", disabled: noOnline,
            title: allSelected
              ? "Bỏ chọn mọi máy; lệnh tiếp theo áp dụng cho cả phòng"
              : "Chọn tất cả máy trực tuyến trong phòng (Ctrl+A chọn máy đang hiện)",
            run: () => toggleSelectAll() },
          { label: "Bỏ chọn", icon: "x", disabled: selectedUids.size === 0,
            title: "Bỏ chọn mọi máy; lệnh tiếp theo áp dụng cho cả phòng",
            run: () => clearSelection() },
          { sep: true },
          { pair: [
            { label: "Khóa màn hình", icon: "lock", disabled: noOnline,
              title: "Khóa màn hình, phím và chuột của cả phòng",
              run: ctxRoomRun(() => applyAction("lock")) },
            { label: "Mở khóa", icon: "unlock", disabled: noOnline,
              title: "Mở khóa màn hình cho cả phòng",
              run: ctxRoomRun(() => applyAction("unlock")) },
          ] },
          { pair: [
            { label: "Khóa Internet", icon: "globe", disabled: noOnline,
              title: "Khóa Internet trên cả phòng, áp dụng ngay không hỏi lại",
              run: ctxRoomRun(() => setClassroomRule("internet_lock", true)) },
            { label: "Mở Internet", icon: "wifi", disabled: noOnline,
              title: "Mở Internet trên cả phòng, áp dụng ngay không hỏi lại",
              run: ctxRoomRun(() => setClassroomRule("internet_lock", false)) },
          ] },
          { sep: true },
          { label: "Điểm danh cả phòng", icon: "clipboard-check", primary: true,
            disabled: noOnline,
            title: "Hiện hộp thoại để học sinh tự gõ Họ tên và Lớp trên cả phòng",
            run: ctxRoomRun(() => applyAction("checkin")) },
          { label: "Bảng điểm danh & nhật ký", icon: "list-checks",
            title: "Mở bảng điểm danh và nhật ký tiết theo ngày: sửa tên học sinh, xuất CSV",
            run: () => openAttendancePanel() },
          { pair: [
            { label: "Chiếu GV", icon: "cast", disabled: noOnline,
              title: "Chiếu màn hình giáo viên tới cả phòng",
              run: ctxRoomRun(() => openBroadcastModal("teacher")) },
            { label: "Chiếu bài bạn", icon: "presentation", disabled: noOnline,
              title: "Chiếu bài mẫu từ 1 máy học sinh cho cả lớp xem",
              run: ctxRoomRun(() => openBroadcastModal("student")) },
          ] },
          { label: "App đang mở (cả phòng)", icon: "apps",
            title: "Liệt kê từng máy đang mở ứng dụng nào, ứng dụng đang dùng và tiêu đề cửa sổ",
            run: () => {
              const q = document.getElementById("apps-filter-q");
              if (q) q.value = "";
              openAppsPanel();
            } },
          { label: "Lịch phòng máy", icon: "calendar",
            title: "Mở lịch phòng máy theo tuần (thứ 2–thứ 7, sáng/chiều 5 tiết)",
            run: () => {
              const panel = document.getElementById("schedule-panel");
              if (panel && panel.classList.contains("hidden")) toggleSchedulePanel();
            } },
        ]);
    }

    function openCardCtxMenu(x, y, station) {
      const uid = station.uid;
      ctxMenuUid = uid;
      // Select this machine first: the menu, the selection chip and every
      // scoped command then agree on exactly this machine.
      selectOnlyStation(uid);
      const s = stations.find(st => st.uid === uid) || station;
      ensureStationSignals(s);
      const offline = s.status === "offline";
      const internetLocked = typeof ruleValueOf === "function"
        ? ruleValueOf(s, "internet_lock") : null;
      const hasSignal = typeof hasStudentSignal === "function"
        ? hasStudentSignal(s) : !!(s.hand || s.student_message);
      const label = stationNumberLabel(s);
      const examProtected = typeof examGuardMachineProtected === "function"
        && examGuardMachineProtected(s.machineId);
      const examTitle = examProtected
        ? `${label} thuộc ca kiểm tra chưa thu đủ bài: lệnh này tạm khóa, mở đúng ca ở dải trạng thái phía trên lưới để thu/kết thúc trước`
        : "";
      const hint = offline ? "Ngoại tuyến — chỉ bật máy (WOL) / sửa số máy"
        : s.locked || s.blank ? "Đang khóa màn hình"
        : s.hand ? "Đang giơ tay"
        : String(s.appName || s.app || "").trim();
      openCtxMenu(x, y, `${label} · ${stationDisplayName(s)}`, hint, [
        { pair: [
          { label: "Xem HD", icon: "eye", disabled: offline, primary: true,
            title: `Xem màn hình ${label} cỡ lớn (chưa điều khiển)`,
            run: ctxCardRun(uid, () => openRemoteModal(uid, false)) },
          { label: "Điều khiển HD", icon: "cursor", disabled: offline || examProtected, primary: true,
            title: examTitle || `Xem và điều khiển chuột, bàn phím của ${label}`,
            run: ctxCardRun(uid, () => openRemoteModal(uid, true)) },
        ] },
        { pair: [
          { label: "Khóa màn hình", icon: "lock",
            disabled: offline || s.locked || examProtected,
            title: examTitle || (s.locked ? `${label} đang khóa rồi` : `Khóa màn hình, phím và chuột của ${label}`),
            run: ctxCardRun(uid, () => applyAction("lock")) },
          { label: "Mở khóa", icon: "unlock",
            disabled: offline || !(s.locked || s.blank),
            title: s.locked || s.blank ? `Mở khóa màn hình cho ${label}` : `${label} không đang khóa`,
            run: ctxCardRun(uid, () => applyAction("unlock")) },
        ] },
        { pair: [
          { label: "Khóa Internet", icon: "globe",
            disabled: offline || internetLocked === true || examProtected,
            title: examTitle || (internetLocked === true
              ? `Internet của ${label} đang khóa rồi`
              : `Khóa Internet trên ${label}, áp dụng ngay không hỏi lại`),
            run: ctxCardRun(uid, () => setClassroomRule("internet_lock", true)) },
          { label: "Mở Internet", icon: "wifi",
            disabled: offline || internetLocked === false || examProtected,
            title: examTitle || (internetLocked === false
              ? `Internet của ${label} đang mở rồi`
              : `Mở Internet trên ${label}, áp dụng ngay không hỏi lại`),
            run: ctxCardRun(uid, () => setClassroomRule("internet_lock", false)) },
        ] },
        { sep: true },
        { label: s.student_message ? "Trả lời tin nhắn" : "Gửi thông báo",
          icon: s.student_message ? "reply" : "message", disabled: offline,
          title: s.student_message
            ? `Trả lời tin nhắn của ${label}`
            : `Soạn thông báo gửi riêng tới ${label}`,
          run: () => { if (s.student_message) replyToStudent(uid); else focusTeacherMessage(uid); } },
        { label: s.hand ? "Hạ tay / đã xử lý" : "Đánh dấu đã xử lý",
          icon: "hand", disabled: offline || !hasSignal,
          title: hasSignal
            ? `Hạ tay và đánh dấu đã xử lý cho ${label}`
            : `${label} không giơ tay và không có tin nhắn chờ xử lý`,
          run: () => handleStudentSignal(uid) },
        { pair: [
          { label: "Gửi file...", icon: "upload", disabled: offline || examProtected,
            title: examTitle || `Chọn một file trên máy giáo viên gửi vào Desktop\\BaiTap của ${label}`,
            run: ctxCardRun(uid, () => applyAction("send_file")) },
          { label: "Thu bài", icon: "download", disabled: offline || examProtected,
            title: examTitle || `Thu bài từ Desktop\\NopBai của ${label} về thư mục lưu đã chọn`,
            run: ctxCardRun(uid, () => applyAction("collect")) },
        ] },
        { label: "Gửi cả thư mục", icon: "folder", disabled: offline || examProtected,
          title: examTitle || `Gửi toàn bộ thư mục gửi đã chọn (kể cả thư mục con) vào Desktop\\BaiTap của ${label}`,
          run: ctxCardRun(uid, () => sendWholeFolder()) },
        { sep: true },
        { label: "Mở 1 ứng dụng...", icon: "apps", disabled: offline || examProtected,
          title: examTitle || `Mở 1 ứng dụng trên ${label}`,
          run: ctxCardRun(uid, () => openLaunchFleetModal()) },
        { label: "App đang mở của máy này", icon: "list-checks", disabled: offline,
          title: `Liệt kê ứng dụng đang mở trên ${label}`,
          run: () => {
            const q = document.getElementById("apps-filter-q");
            if (q) q.value = String(s.id || s.machine_number || "").trim();
            openAppsPanel();
          } },
        { label: "Tắt hết App máy này", icon: "ban", danger: true, disabled: offline || examProtected,
          title: examTitle || `Tắt toàn bộ ứng dụng học sinh đang mở trên ${label} (có hỏi xác nhận, giữ Windows & MayTram)`,
          run: ctxCardRun(uid, () => closeAllAppsFleet()) },
        { label: "Chiếu bài máy này cho cả lớp", icon: "presentation",
          disabled: offline || !s.machineId || examProtected,
          title: examTitle || `Chiếu màn hình ${label} làm bài mẫu cho cả phòng xem`,
          run: () => {
            // Recipients are the whole room, this machine is the source.
            clearSelection();
            openBroadcastModal("student");
            const sel = document.getElementById("bc-student-select");
            if (sel && s.machineId
                && Array.from(sel.options).some(o => o.value === s.machineId)) {
              sel.value = s.machineId;
            }
          } },
        { sep: true },
        { label: "Sửa số máy", icon: "pencil",
          title: `Sửa số máy của ${label} (lưu lại cho các lần sau)`,
          run: () => {
            editingNumberUid = uid;
            renderGrid();
            setTimeout(() => {
              const input = document.querySelector(
                `[data-field="machine-number"][data-uid="${CSS.escape(uid)}"]`);
              if (input) {
                input.scrollIntoView({ block: "center", behavior: "smooth" });
                input.focus({ preventScroll: true });
                input.select();
              }
            }, 30);
          } },
        { sep: true },
        { label: "Xóa máy này khỏi phòng (thu hồi)", icon: "ban", danger: true,
          title: "Ngắt kết nối và chặn khóa thiết bị cũ; máy muốn vào lại phải cài lại + nhập mã phòng",
          run: () => revokeStation(uid) },
        { pair: [
          { label: "Bật máy (WOL)", icon: "zap", disabled: !offline,
            title: offline
              ? `Gửi gói Magic Packet bật ${label} từ xa`
              : `${label} đang trực tuyến rồi`,
            run: ctxCardRun(uid, () => applyAction("wol_on")) },
          { label: "Khởi động lại", icon: "refresh", danger: true, disabled: offline || examProtected,
            title: examTitle || (offline
              ? `${label} đang ngoại tuyến nên chưa khởi động lại từ xa được`
              : `Khởi động lại ${label} từ xa sau 10 giây (có hỏi xác nhận; bài chưa lưu có thể mất)`),
            run: ctxCardRun(uid, () => applyAction("power_restart")) },
        ] },
        { label: "Tắt máy", icon: "power", danger: true, disabled: offline || examProtected,
          title: examTitle || (offline
            ? `${label} đang ngoại tuyến nên chưa tắt từ xa được`
            : `Tắt ${label} từ xa sau 10 giây (có hỏi xác nhận; bài chưa lưu có thể mất)`),
          run: ctxCardRun(uid, () => applyAction("power_off")) },
      ]);
    }

    // The native browser menu is suppressed everywhere in the app
    // (this is a classroom console, not a web page) EXCEPT in text-like
    // fields — text/password/search/number inputs, textarea and
    // contenteditable — where paste/select-all must stay native.
    // Inside the machine grid the custom menu replaces it; elsewhere
    // right-click simply does nothing.
    document.addEventListener("contextmenu", (ev) => {
      if (!ev.target || !ev.target.closest) return;
      const field = ev.target.closest("input, textarea");
      if (field) {
        const type = String(field.type || "text").toLowerCase();
        if (field.tagName === "TEXTAREA"
            || ["text", "password", "search", "number"].includes(type)) return;
      }
      if (ev.target.isContentEditable) return;
      ev.preventDefault();
      const grid = ev.target.closest("#tab-monitor");
      if (!grid) return;
      const card = ev.target.closest("[data-card-uid]");
      const station = card
        ? stations.find(s => s.uid === card.dataset.cardUid) : null;
      if (station) openCardCtxMenu(ev.clientX, ev.clientY, station);
      else openRoomCtxMenu(ev.clientX, ev.clientY);
    });

    // Close on outside press (any button), Escape, scroll, resize, blur.
    // Opening another menu/panel/modal closes it via closeAllMenus above.
    document.addEventListener("pointerdown", (ev) => {
      if (ctxMenuIsOpen() && !(ev.target.closest && ev.target.closest("#ctx-menu"))) {
        closeCtxMenu();
      }
    }, true);
    document.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && ctxMenuIsOpen()) {
        // Only this menu closes; do not also exit layout editing etc.
        ev.preventDefault();
        ev.stopImmediatePropagation();
        closeCtxMenu();
      }
    });
    document.addEventListener("scroll", (ev) => {
      if (ctxMenuIsOpen()
          && !(ev.target && ev.target.closest && ev.target.closest("#ctx-menu"))) {
        closeCtxMenu();
      }
    }, true);
    window.addEventListener("resize", closeCtxMenu);
    window.addEventListener("blur", closeCtxMenu);
    document.addEventListener("dragstart", closeCtxMenu);

    async function revokeStation(uid) {
      const s = stations.find(st => st.uid === uid);
      if (!s || !s.machineId) { await showNoticeModal({ title: "Xóa máy khỏi phòng", message: "Chưa xác định được máy cần xóa." }); return; }
      const label = stationNumberLabel(s);
      const demo = !liveMode || forceDemoPreview;
      const ok = await showConfirmModal({
        title: demo ? `[Demo] Xóa ${label} mẫu khỏi phòng mẫu?` : `Xóa ${label} khỏi phòng?`,
        message: demo
          ? "Demo · dữ liệu giả: chỉ xóa thẻ máy mẫu khỏi lưới Demo tại chỗ, không thu hồi khóa thiết bị và không chạm máy thật. Mở lại Demo sẽ nạp đủ 40 máy mẫu."
          : "Máy sẽ bị ngắt ngay, khóa thiết bị cũ bị chặn kể cả đổi tên/IP. Muốn vào lại phải cài lại chương trình máy học sinh và nhập đúng mã phòng 4 ký tự. Thao tác này không gỡ cài đặt trên máy học sinh.",
        confirmText: demo ? "Xóa máy mẫu" : "Xóa và thu hồi", danger: true,
      });
      if (!ok) return;
      if (demo) {
        if (typeof removeStation === "function") removeStation(uid);
        addLog("info", `[Demo] Đã xóa ${label} mẫu khỏi lưới Demo (dữ liệu giả, không thu hồi máy thật)`);
        return;
      }
      try {
        const res = await fetch(`${API_BASE}/api/stations/revoke`, {
          method: "POST", cache: "no-store",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify({ machine_id: s.machineId }),
        });
        const data = await res.json().catch(() => null);
        if (!res.ok || !data || data.ok === false) throw new Error((data && data.error) || `Máy giáo viên trả lỗi HTTP ${res.status}.`);
        if (typeof removeStation === "function") removeStation(uid);
        await showNoticeModal({ title: "Đã xóa máy khỏi phòng", message: `Đã xóa ${label} khỏi phòng và thu hồi quyền.` });
        if (typeof pollLiveServer === "function") pollLiveServer(true);
      } catch (e) { await showNoticeModal({ title: "Chưa xóa được máy", message: e.message || "Chưa xóa được máy." }); }
    }
