    document.addEventListener("click", (ev) => {
      if (suppressNextGridClick && ev.target.closest("#pc-grid-root")) {
        suppressNextGridClick = false;
        ev.preventDefault();
        ev.stopPropagation();
        return;
      }
      const menuBtn = ev.target.closest("[data-menu-btn]");
      if (menuBtn) {
        ev.stopPropagation();
        toggleMenu(menuBtn.dataset.menuBtn);
        return;
      }
      if (ev.target.closest(".menu-panel")) {
        const item = ev.target.closest("button");
        if (item && !item.dataset.keepOpen) closeAllMenus();
      } else if (!ev.target.closest(".menu-wrap, .overlay-panel, #rooms-panel, #pairing-panel, #btn-install-student, #btn-student-update, #update-panel, #btn-exam-panel, #exam-panel, #exam-guard-strip, #right-drawer, #left-sidebar, #layout-editor, #btn-rooms, #btn-filter-edge, #remote-modal, #launch-fleet-modal, #mobile-lan-modal, #btn-mobile-lan, #broadcast-modal, #broadcast-live-bar, #mobile-drawer, #btn-mobile-drawer, #mobile-bottom-bar, #mobile-pin-overlay, #qlpm-dialog-modal")) {
        // Click outside every menu/panel closes the open one (only one
        // is ever open; see closeAllPopups). This includes clicks in
        // the machine grid / on a card: those close stray popups but
        // keep the layout-editing session (and its editor panel)
        // alive, so the card edit bar (name, row, ◀ ▶, remove) works.
        // Edit mode ends via "Xong", Escape, or opening another
        // menu/panel — not via an outside click.
        closeAllPopups(editLayoutMode ? "layout-editor" : "",
          { keepEditLayout: true });
      }
      const actionEl = ev.target.closest("[data-action]");
      if (actionEl) {
        const uid = actionEl.dataset.uid || "";
        switch (actionEl.dataset.action) {
          case "toggle-check": toggleCheck(uid, ev); return;
          case "open-remote": ev.stopPropagation(); openRemoteModal(uid); return;
          case "save-machine-number": {
            ev.stopPropagation();
            const editor = actionEl.closest("[data-machine-number-editor]");
            const input = editor ? editor.querySelector('[data-field="machine-number"]') : null;
            saveMachineNumber(uid, input ? input.value : undefined);
            return;
          }
          case "edit-machine-number": {
            ev.stopPropagation();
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
            return;
          }
          case "cancel-machine-number":
            ev.stopPropagation();
            editingNumberUid = "";
            delete machineNumberDrafts[uid];
            renderGrid();
            return;
          case "hand-clear":
          case "handle-signal": ev.stopPropagation(); handleStudentSignal(uid); return;
          case "reply-student": ev.stopPropagation(); replyToStudent(uid); return;
          case "move-station": ev.stopPropagation(); moveStation(uid, Number(actionEl.dataset.delta || 0)); return;
          case "remove-station": ev.stopPropagation(); removeStation(uid); return;
          case "delete-row": deleteRow(Number(actionEl.dataset.rowIdx)); return;
          case "select-row": ev.stopPropagation(); selectRow(actionEl.dataset.row || "", ev); return;
          case "attendance-save": saveAttendanceEntry(actionEl.dataset.id || ""); return;
          case "send-from-folder": ev.stopPropagation(); sendFromFolder(actionEl.dataset.filename || ""); return;
          case "poll-live": pollLiveServer(true); return;
          case "firewall-repair": repairFirewall(); return;
          case "demo-preview": switchToDemoPreview(); return;
          default: break;
        }
      }
      if (ev.target.closest("[data-edit-bar]")) return;
      if (ev.target.closest("[data-machine-number-editor]")) return;
      const card = ev.target.closest("[data-card-uid]");
      if (card) selectStation(card.dataset.cardUid, ev);
    });
    document.addEventListener("input", (ev) => {
      const el = ev.target.closest ? ev.target.closest('[data-field="machine-number"]') : null;
      if (el && el.dataset.uid) machineNumberDrafts[el.dataset.uid] = el.value;
    });
    document.addEventListener("keydown", (ev) => {
      if (isDialogModalOpen()) {
        if (ev.key === "Escape") {
          ev.preventDefault();
          resolveDialogModal(false);
          return;
        }
        if (ev.key === "Tab") {
          const ids = ["qlpm-dialog-cancel", "qlpm-dialog-extra", "qlpm-dialog-ok"];
          const buttons = ids.map(id => document.getElementById(id))
            .filter(btn => btn && btn.style.display !== "none" && !btn.classList.contains("hidden"));
          if (buttons.length) {
            ev.preventDefault();
            const idx = buttons.indexOf(document.activeElement);
            const next = ev.shiftKey
              ? buttons[(idx <= 0 ? buttons.length : idx) - 1]
              : buttons[(idx + 1) % buttons.length];
            next.focus();
          }
          return;
        }
        if (ev.key === "Enter" && !ev.shiftKey && !ev.ctrlKey && !ev.altKey && !ev.metaKey) {
          ev.preventDefault();
          const active = document.activeElement;
          if (active && active.id === "qlpm-dialog-cancel") resolveDialogModal(false);
          else if (active && active.id === "qlpm-dialog-extra") resolveDialogModal("extra");
          else if (active && active.id === "qlpm-dialog-ok") resolveDialogModal(true);
          return;
        }
        return;
      }
      // Ctrl+A selects every machine card currently shown in the grid
      // (teacher feedback 27/12/2026: it only highlighted UI text).
      // Inside a text field it keeps the normal select-text behaviour,
      // and while controlling a student screen the key goes there.
      if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && (ev.key === "a" || ev.key === "A")
          && !remoteModalIsOpen()
          && !ev.target.closest("input, textarea, select, [contenteditable]")) {
        ev.preventDefault();
        const visibleUids = Array.from(document.querySelectorAll("[data-card-uid]"))
          .map(card => card.dataset.cardUid);
        const onlineVisible = visibleUids.filter(uid =>
          stations.some(st => st.uid === uid && st.status !== "offline"));
        selectedUids = new Set(onlineVisible.length ? onlineVisible : visibleUids);
        const online = stations.filter(st => st.status !== "offline");
        selectAllExplicit = online.length > 0 && selectedUids.size === online.length
          && online.every(st => selectedUids.has(st.uid));
        const first = stations.find(st => selectedUids.has(st.uid));
        if (first) { inspectedUid = first.uid; inspectedId = first.id; lastClickedUid = first.uid; }
        if (window.getSelection) window.getSelection().removeAllRanges();
        renderGrid();
        return;
      }
      const el = ev.target.closest ? ev.target.closest('[data-field="machine-number"]') : null;
      if (el && ev.key === "Enter") {
        ev.preventDefault();
        saveMachineNumber(el.dataset.uid, el.value);
        return;
      }
      if (el && ev.key === "Escape") {
        ev.preventDefault();
        editingNumberUid = "";
        delete machineNumberDrafts[el.dataset.uid];
        renderGrid();
        return;
      }
      if (ev.key === "Escape" && !remoteModalIsOpen()) {
        // Escape is an explicit exit: it closes the layout editor
        // panel AND turns edit mode off (no keepEditLayout here).
        closeLaunchFleetModal();
        if (typeof closeMobileLanModal === "function") closeMobileLanModal();
        if (typeof closeBroadcastModal === "function") closeBroadcastModal();
        if (typeof closeMobileDrawer === "function") closeMobileDrawer();
        closeAllPopups();
      }
    });
    document.addEventListener("change", (ev) => {
      const el = ev.target.closest("[data-field]");
      if (!el) return;
      if (el.dataset.field === "station-label") updateStationLabel(el.dataset.uid, el.value);
      else if (el.dataset.field === "station-row") updateStationRow(el.dataset.uid, el.value);
      else if (el.dataset.field === "row-name") renameRow(Number(el.dataset.rowIdx), el.value);
    });
    document.addEventListener("dblclick", (ev) => {
      const inspector = ev.target.closest("[data-inspector-uid]");
      if (inspector) {
        ensureDblclickSelection(inspector.dataset.inspectorUid, ev);
        openRemoteModal(inspector.dataset.inspectorUid);
        return;
      }
      if (ev.target.closest("button, input, select, textarea, a, [data-edit-bar], [data-machine-number-editor]")) return;
      const card = ev.target.closest("[data-card-uid]");
      if (card) {
        ensureDblclickSelection(card.dataset.cardUid, ev);
        openRemoteModal(card.dataset.cardUid);
      }
    });
    document.addEventListener("dragstart", (ev) => {
      const card = ev.target.closest("[data-card-uid]");
      if (card) onDragStart(card.dataset.cardUid, ev, card);
    });
    document.addEventListener("dragend", (ev) => {
      const card = ev.target.closest("[data-card-uid]");
      if (card) onDragEnd(ev, card);
    });
    document.addEventListener("dragover", (ev) => {
      const card = ev.target.closest("[data-card-uid]");
      if (card) { onDragOver(ev, card); return; }
      const row = ev.target.closest("[data-row-container]");
      if (row) onDragOver(ev, row);
    });
    document.addEventListener("dragleave", (ev) => {
      const card = ev.target.closest("[data-card-uid]");
      if (card) { onDragLeave(ev, card); return; }
      const row = ev.target.closest("[data-row-container]");
      if (row) onDragLeave(ev, row);
    });
    document.addEventListener("drop", (ev) => {
      const card = ev.target.closest("[data-card-uid]");
      if (card) { onDropCard(card.dataset.cardUid, ev); return; }
      const row = ev.target.closest("[data-row-container]");
      if (row) onDropRowContainer(row.dataset.rowContainer, ev);
    });

    if (IS_MOBILE_LAN) document.body.classList.add("client-mobile-lan");
    if (typeof syncMobileColsButton === "function") syncMobileColsButton();
    syncRowControls();
    bindRubberBandSelection();
    bindHoverPreview();
    updateFilesPanel();
    bindRemoteInput();
    updateCommunicationPanel();
    renderRulesPanel();
    renderLogs();
    if (typeof applyDisplayModes === "function") applyDisplayModes(false);
    syncGridColsUI(); // Vừa cả phòng tự động hoặc số cột chỉnh tay đã nhớ
    renderGrid();
    // Đổi kích thước cửa sổ: lưới vừa cả phòng tự tính lại số cột.
    let fitResizeTimer = null;
    window.addEventListener("resize", () => {
      if (!gridAutoFit || (typeof isMobileViewport === "function" && isMobileViewport())) return;
      if (fitResizeTimer) clearTimeout(fitResizeTimer);
      fitResizeTimer = setTimeout(() => renderGrid(), 160);
    });
    updateSelectionUI();
    if (IS_MOBILE_LAN && !currentApiToken) {
      if (typeof showMobilePinOverlay === "function") showMobilePinOverlay();
    } else {
      probeServerConnection(false);
    }
    // Dải trạng thái ca kiểm tra luôn hiện ngoài panel: tự làm mới
    // kể cả khi panel đóng (chỉ đọc /api/exam/sessions + status).
    if (typeof startExamGuardPolling === "function") startExamGuardPolling();
