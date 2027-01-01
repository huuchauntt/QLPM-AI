    function remoteModalIsOpen() {
      const modal = document.getElementById("remote-modal");
      return !!modal && !modal.classList.contains("hidden");
    }

    let remoteSinglePollInFlight = false;

    function updateRemoteControlUI() {
      const viewBtn = document.getElementById("rm-view-btn");
      const ctrlBtn = document.getElementById("rm-ctrl-btn");
      const viewport = document.getElementById("rm-viewport");
      const status = document.getElementById("rm-control-status");
      if (viewBtn) viewBtn.setAttribute("aria-pressed", remoteControlActive ? "false" : "true");
      if (ctrlBtn) ctrlBtn.setAttribute("aria-pressed", remoteControlActive ? "true" : "false");
      const examProtected = typeof examGuardMachineProtected === "function"
        && typeof remoteMachineId !== "undefined" && remoteMachineId
        && examGuardMachineProtected(remoteMachineId);
      if (ctrlBtn) {
        ctrlBtn.disabled = !!examProtected;
        ctrlBtn.title = examProtected
          ? "Máy đang thuộc ca kiểm tra chưa thu đủ bài: chỉ xem màn hình, chưa điều khiển chuột/phím được"
          : "Điều khiển chuột và bàn phím của máy học sinh đang xem";
      }
      if (viewport) viewport.classList.toggle("remote-controlling", remoteControlActive);
      if (status) {
        status.textContent = (!liveMode || forceDemoPreview)
          ? "Demo · dữ liệu giả: khung hình mẫu, chuột/phím chỉ mô phỏng tại chỗ, không gửi tới máy thật."
          : remoteControlActive
          ? "ĐANG ĐIỀU KHIỂN — chuột và bàn phím gửi tới máy học sinh. Bấm Chỉ xem để dừng điều khiển."
          : examProtected
            ? "Máy đang thuộc ca kiểm tra chưa thu đủ bài — chỉ xem màn hình, nút Điều khiển tạm khóa tới khi thu/kết thúc ca."
            : "Chế độ Chỉ xem — ảnh HD cập nhật khoảng 0,5 giây/lần (poll riêng 1 máy). Bấm Điều khiển để dùng chuột và bàn phím.";
      }
    }

    function applySingleLiveStation(st) {
      if (!st || !st.machine_id) return null;
      const idx = stations.findIndex(x => x.machineId === st.machine_id);
      if (idx < 0) return null;
      const prev = stations[idx];
      const hasField = (obj, key) => obj && Object.prototype.hasOwnProperty.call(obj, key)
        && obj[key] !== null && obj[key] !== undefined;
      const appName = st.active_app || prev.appName || "Desktop sạch";
      const appTitle = st.window_title || appName;
      const hasViolations = Number(st.violations_count || 0) > 0;
      const collected = Array.isArray(st.collected_files) ? st.collected_files : prev.collectedFiles;
      const nextSeq = Number(st.thumb_seq || 0);
      prev.hostname = st.hostname || prev.hostname;
      if (st.student_name) prev.student = st.student_name;
      if (st.user_name) prev.user_name = st.user_name;
      prev.peerAddr = st.peer_addr || prev.peerAddr;
      prev.appType = inferAppType(appName);
      prev.appName = appName;
      prev.app = appTitle;
      if (Array.isArray(st.running_apps)) prev.runningApps = st.running_apps;
      prev.cpu = Number(st.cpu_pct || 0);
      prev.ram = Number(st.ram_pct || 0);
      prev.locked = !!st.locked;
      prev.violationsCount = Number(st.violations_count || 0);
      prev.alert = hasViolations;
      prev.status = hasViolations ? "alert" : (prev.locked ? "locked" : "online");
      prev.hand = !!st.hand;
      if (hasField(st, "student_message")) prev.student_message = String(st.student_message || "");
      if (hasField(st, "checkin_pending")) prev.checkin_pending = !!st.checkin_pending;
      if (hasField(st, "bubble_enabled")) prev.bubble_enabled = !!st.bubble_enabled;
      if (hasField(st, "bubble_locked")) prev.bubble_locked = !!st.bubble_locked;
      if (hasField(st, "chat_enabled")) prev.chat_enabled = !!st.chat_enabled;
      if (hasField(st, "usb_locked")) prev.usb_locked = !!st.usb_locked;
      if (hasField(st, "usb_lock_error")) prev.usb_lock_error = String(st.usb_lock_error || "");
      prev.collectedFiles = collected;
      prev.submitted = collected.length > 0;
      if (hasField(st, "collected_dir")) prev.collected_dir = String(st.collected_dir || "");
      if ("last_collect_summary" in st) prev.last_collect_summary = st.last_collect_summary;
      prev.hasThumb = !!st.has_thumb;
      prev.thumbSize = Number(st.thumb_size || 0);
      prev.thumbFormat = st.thumb_format || prev.thumbFormat || "jpeg";
      prev.thumbMissingSince = prev.hasThumb ? 0 : (prev.thumbMissingSince || Date.now());
      prev.thumbSeqSince = prev.hasThumb
        ? (prev.thumbSeq === nextSeq && prev.thumbSeqSince ? prev.thumbSeqSince : Date.now())
        : 0;
      prev.thumbSeq = nextSeq;
      CLASS_RULE_KEYS.forEach(key => {
        const val = ruleValueOf(st, key);
        if (val !== null) prev.rules[key] = val;
      });
      return prev;
    }

    async function pollSingleRemoteStation(machineId) {
      if (!machineId || remoteSinglePollInFlight || !liveMode || forceDemoPreview || !remoteModalIsOpen()) return;
      remoteSinglePollInFlight = true;
      const epoch = roomSwitchEpoch;
      try {
        const st = await fetchJsonWithTimeout(
          `${API_BASE}/api/station/${encodeURIComponent(machineId)}`,
          2000
        );
        if (epoch !== roomSwitchEpoch || remoteMachineId !== machineId || !remoteModalIsOpen()) return;
        const updated = applySingleLiveStation(st);
        if (updated) {
          refreshOpenRemoteModal();
          const cardEl = document.querySelector(`[data-card-uid="${CSS.escape(updated.uid)}"]`);
          if (cardEl && typeof patchStationCard === "function") {
            patchStationCard(cardEl, updated);
          }
        }
      } catch (err) {
        if (epoch !== roomSwitchEpoch || remoteMachineId !== machineId || !remoteModalIsOpen()) return;
        if (err && /404/.test(String(err.message || ""))) {
          const target = stations.find(x => x.machineId === machineId);
          if (target) {
            target.status = "offline";
            ThumbQueue.abortMachine(machineId);
            const cardEl = document.querySelector(`[data-card-uid="${CSS.escape(target.uid)}"]`);
            if (cardEl && typeof patchStationCard === "function") patchStationCard(cardEl, target);
          }
          const placeholder = document.getElementById("rm-placeholder");
          const img = document.getElementById("rm-screen-img");
          if (img) img.style.display = "none";
          if (placeholder) {
            placeholder.style.display = "flex";
            placeholder.textContent = "Máy học sinh vừa mất kết nối.";
          }
        }
      } finally {
        remoteSinglePollInFlight = false;
      }
    }

    function refreshOpenRemoteModal() {
      if (!remoteModalIsOpen()) return;
      const s = stations.find(x => x.uid === inspectedUid);
      if (!s || s.status === "offline") return;
      ensureStationSignals(s);
      document.getElementById("rm-id").textContent = stationNumberLabel(s);
      document.getElementById("rm-title").textContent = (!liveMode || forceDemoPreview)
        ? `${stationDisplayName(s)} (${s.row}) — Demo · dữ liệu giả (không phải ảnh màn hình thật)`
        : `${stationDisplayName(s)} (${s.row}) — Màn hình trực tiếp`;
      const signals = [
        s.locked ? "Đang khóa" : "",
        s.hand ? "Giơ tay" : "",
        s.bubble_enabled ? `Bong bóng bật${s.bubble_locked ? " (đã khóa)" : ""}` : "Bong bóng tắt",
        s.chat_enabled ? "Giao tiếp mở" : "Giao tiếp đóng",
        s.checkin_pending ? "Chờ điểm danh" : "",
        s.student_message ? "Có tin nhắn mới" : ""
      ].filter(Boolean).join(" · ");
      document.getElementById("rm-sub").textContent = `Đang mở: ${s.app} · CPU ${s.cpu}% · RAM ${s.ram}%${signals ? ` · ${signals}` : ""}`;
      const img = document.getElementById("rm-screen-img");
      const placeholder = document.getElementById("rm-placeholder");
      if (liveMode && !forceDemoPreview && s.hasThumb && s.machineId) {
        img.dataset.thumbMachine = s.machineId;
        const url = thumbObjectUrl(s, true);
        if (url && img.src !== url) img.src = url;
        img.style.display = url ? "" : "none";
        placeholder.style.display = url ? "none" : "flex";
        if (!url) placeholder.textContent = "Đang chờ ảnh màn hình HD…";
      } else if (liveMode && !forceDemoPreview) {
        img.style.display = "none";
        placeholder.style.display = "flex";
        placeholder.textContent = "Đang chờ ảnh màn hình HD từ máy học sinh…";
      } else {
        img.style.display = "none";
        placeholder.style.display = "flex";
        placeholder.innerHTML = `<div>${screenPreviewHTML(s, true)}</div>`;
      }
      const appsHtml = `<span class="font-semibold text-[#64748b]">Tiến trình đang mở:</span>` +
        s.runningApps.map(a => `<span class="px-2 py-0.5 rounded-full bg-[#a6d9e5]/45 text-[#0f4c5c] font-medium">${escapeHtml(a)}</span>`).join("");
      if (appsHtml !== remoteLastAppsHtml) {
        document.getElementById("rm-apps").innerHTML = appsHtml;
        remoteLastAppsHtml = appsHtml;
      }
      updateRemoteControlUI();
    }

    // Command-bar "Điều khiển HD": only the ONE machine the teacher has
    // actually selected may be controlled. inspectedUid alone is not a
    // selection (it defaults to / falls back to the first station), so
    // with no selection, select-all, or several machines selected this
    // must stop and ask instead of silently controlling a machine.
    function openRemoteForSelected(startControlling = true) {
      const selected = (typeof selectedUids !== "undefined" && !selectAllExplicit)
        ? stations.filter(s => selectedUids.has(s.uid)) : [];
      if (selected.length !== 1) {
        addLog("alert", selected.length === 0
          ? "Chưa chọn máy để điều khiển HD: thầy nhấp chọn đúng 1 máy trên lưới trước (chưa chọn máy nào thì lệnh áp dụng cả phòng, không điều khiển riêng một máy được)."
          : `Đang chọn ${selected.length} máy: thầy chọn đúng 1 máy rồi bấm Điều khiển HD.`);
        return;
      }
      if (selected[0].status === "offline") {
        addLog("alert", `Máy ${stationNumberLabel(selected[0])} đang ngoại tuyến: thầy chọn một máy đang trực tuyến để điều khiển HD.`);
        return;
      }
      openRemoteModal(selected[0].uid, startControlling);
    }

    // Máy nguồn "Chiếu bài bạn" đang phát ở thông số chiếu riêng:
    // modal Điều khiển HD không được đổi thông số của nó (xin HD
    // 1280x720/700ms hay tụt thumb 480x270/2500ms đều hỏng hình cả
    // lớp đang xem), giống hover xem trước đã né. Server cũng bỏ
    // qua SetStreamMode tới máy nguồn; né ở đây để không gửi lệnh
    // thừa và không phụ thuộc một phía.
    function isBroadcastExhibitSource(machineId) {
      return !!machineId
        && typeof broadcastStatus !== "undefined" && !!broadcastStatus.active
        && broadcastStatus.source_machine_id === machineId;
    }

    function openRemoteModal(uidOrId, startControlling = false) {
      const s = stations.find(x => x.uid === uidOrId || x.id === uidOrId);
      if (!s || s.status === "offline") {
        // Failed open must not close popups / end layout editing.
        addLog("alert", "Chưa mở được điều khiển HD: hãy chọn một máy đang trực tuyến trên lưới trước.");
        return;
      }
      // The machine being viewed/controlled becomes the ONLY selection,
      // however the modal was opened (card button, double-click, context
      // menu, mobile tap): selection chip, inspector and every scoped
      // command then agree on exactly this machine.
      selectOnlyStation(s.uid);
      // Hover preview may have switched this machine to HD: transfer
      // ownership to the remote modal instead of restoring thumb mode
      // (closeAllPopups -> hideHoverPreview) and racing the HD request.
      if (typeof hoverHdMachineId !== "undefined" && s.machineId
          && hoverHdMachineId === s.machineId) hoverHdMachineId = "";
      // Modal actually opening: one-open rule, ends layout editing.
      closeAllPopups();
      if (liveMode && !forceDemoPreview && remoteMachineId && remoteMachineId !== s.machineId) {
        const previous = remoteMachineId;
        // Mở modal máy khác không được làm máy trước tụt về thumb
        // nếu máy trước là nguồn Chiếu bài bạn.
        if (!isBroadcastExhibitSource(previous)) {
          postApi(`/api/action/stream-mode?mode=thumb&targets=${encodeURIComponent(previous)}`).catch(() => {});
        }
      }
      inspectedUid = s.uid;
      inspectedId = s.id;
      remoteControlActive = !!startControlling
        && !(typeof examGuardMachineProtected === "function"
          && examGuardMachineProtected(s.machineId));
      if (startControlling && !remoteControlActive) {
        addLog("alert", ` Máy ${stationNumberLabel(s)} thuộc ca kiểm tra chưa thu đủ bài: mở ở chế độ Chỉ xem, chưa điều khiển HD được.`);
      }
      remoteLastAppsHtml = "";
      document.getElementById("remote-modal").classList.remove("hidden");
      refreshOpenRemoteModal();
      if (liveMode && !forceDemoPreview && s.machineId) {
        remoteMachineId = s.machineId;
        // Chính máy nguồn: đã ở thông số chiếu, không xin HD modal.
        if (!isBroadcastExhibitSource(s.machineId)) {
          postApi(`/api/action/stream-mode?mode=hd&targets=${encodeURIComponent(s.machineId)}`).catch(() => {});
        }
        if (remotePollTimer) clearInterval(remotePollTimer);
        // Single-station lightweight HD polling (500 ms) via /api/station/<id>.
        remotePollTimer = setInterval(() => {
          if (liveMode && !forceDemoPreview && remoteMachineId && remoteModalIsOpen()) {
            pollSingleRemoteStation(remoteMachineId);
          }
        }, 500);
      }
      updateRemoteControlUI();
      if (remoteControlActive) {
        const viewport = document.getElementById("rm-viewport");
        if (viewport) viewport.focus();
      }
    }

    async function refreshRemoteThumb() {
      const s = stations.find(x => x.uid === inspectedUid);
      if (!s) return;
      if (liveMode && !forceDemoPreview && s.machineId) {
        try {
          await postApi(`/api/action/refresh-thumb?targets=${encodeURIComponent(s.machineId)}`);
          const toast = document.getElementById("status-toast");
          if (toast) toast.textContent = `Đã yêu cầu ảnh màn hình mới từ ${s.id}`;
        } catch (err) {
          addLog("alert", `Lỗi làm mới ảnh ${s.id}: ${err.message}`);
        }
      } else {
        thumbTick = Date.now();
        refreshOpenRemoteModal();
        const status = document.getElementById("rm-control-status");
        if (status) status.textContent = "[Demo] Đã mô phỏng làm mới ảnh máy mẫu — không có ảnh màn hình thật.";
        addLog("info", `[Demo] Mô phỏng làm mới ảnh ${stationNumberLabel(s)} (dữ liệu giả)`);
      }
    }

    async function captureRemoteSnapshot() {
      const s = stations.find(x => x.uid === inspectedUid);
      if (liveMode && !forceDemoPreview && s && s.hasThumb && s.machineId) {
        try {
          const res = await fetch(
`${API_BASE}/api/thumb/${encodeURIComponent(s.machineId)}?seq=${s.thumbSeq || Date.now()}`,
            { cache: "no-store", headers: authHeaders() }
          );
          if (!res.ok) throw new Error(`HTTP ${res.status}`);
          const blob = await res.blob();
          const ext = String(s.thumbFormat || "jpeg").toLowerCase() === "bmp" ? "bmp" : "jpg";
          const url = URL.createObjectURL(blob);
          const a = document.createElement("a");
          a.href = url;
          a.download = `${s.machineId}_screen.${ext}`;
          a.click();
          setTimeout(() => URL.revokeObjectURL(url), 5000);
          const toast = document.getElementById("status-toast");
          if (toast) toast.textContent = `Đã chụp lưu ảnh màn hình ${s.id}`;
        } catch (err) {
          addLog("alert", `Lỗi chụp lưu ảnh màn hình: ${err.message}`);
        }
      } else {
        addLog("alert", liveMode && !forceDemoPreview
          ? "Chưa chụp được ảnh: máy học sinh chưa gửi ảnh màn hình về."
          : "Demo · dữ liệu giả: không có ảnh màn hình thật để chụp lưu; quay lại Live Server rồi chụp.");
      }
      // Keep the HD modal open; capturing is not an exit action.
    }

    function setRemoteControl(active) {
      if (active) {
        const s = stations.find(x => x.uid === inspectedUid);
        if (s && typeof examGuardMachineProtected === "function"
            && examGuardMachineProtected(s.machineId)) {
          addLog("alert", ` Máy ${stationNumberLabel(s)} thuộc ca kiểm tra chưa thu đủ bài: chỉ xem màn hình, chưa điều khiển HD được.`);
          remoteControlActive = false;
          updateRemoteControlUI();
          return;
        }
        if (!remoteModalIsOpen() || !s || s.status === "offline") {
          addLog("alert", "Chưa chọn máy để điều khiển: thầy chọn đúng 1 máy đang trực tuyến trên lưới rồi bấm Điều khiển HD.");
          remoteControlActive = false;
          updateRemoteControlUI();
          return;
        }
      }
      remoteControlActive = !!active;
      updateRemoteControlUI();
      if (remoteControlActive) {
        const viewport = document.getElementById("rm-viewport");
        if (viewport) viewport.focus();
      }
    }

    function closeRemoteModal(skipServerNotify = false) {
      document.getElementById("remote-modal").classList.add("hidden");
      remoteControlActive = false;
      remotePointerDown = false;
      remoteTextKeysDown.clear();
      if (remoteMoveTimer) { clearTimeout(remoteMoveTimer); remoteMoveTimer = null; }
      remotePendingMove = null;
      if (remotePollTimer) {
        clearInterval(remotePollTimer);
        remotePollTimer = null;
      }
      if (!skipServerNotify && liveMode && !forceDemoPreview && remoteMachineId) {
        const mid = remoteMachineId;
        remoteMachineId = null;
        // Đóng modal không tụt máy nguồn Chiếu bài bạn về thumb.
        if (!isBroadcastExhibitSource(mid)) {
          postApi(`/api/action/stream-mode?mode=thumb&targets=${encodeURIComponent(mid)}`).catch(() => {});
        }
      } else {
        remoteMachineId = null;
      }
      updateRemoteControlUI();
    }

    function remoteModifiers(ev) {
      // Conventional bit mask: Shift=1, Ctrl=2, Alt=4, Meta/Windows=8.
      return (ev.shiftKey ? 1 : 0) | (ev.ctrlKey ? 2 : 0) | (ev.altKey ? 4 : 0) | (ev.metaKey ? 8 : 0);
    }

    async function sendRemoteInput(input) {
      const station = stations.find(x => x.uid === inspectedUid);
      const target = remoteMachineId || (station && station.machineId);
      if (!target) return;
      if (!liveMode || forceDemoPreview) {
        const status = document.getElementById("rm-control-status");
        if (status && Number(input.kind) !== 1) {
          const what = Number(input.key) === 27 ? "phím Esc"
            : input.text ? "văn bản" : Number(input.kind) >= 5 ? "phím" : "chuột";
          status.textContent = `[Demo] Đã mô phỏng gửi ${what} tới máy mẫu — không gửi máy thật.`;
        }
        return;
      }
      const params = new URLSearchParams({
        kind: String(input.kind),
        x: String(Math.max(0, Math.min(1000, Math.round(input.x || 0)))),
        y: String(Math.max(0, Math.min(1000, Math.round(input.y || 0)))),
        button: String(input.button || 0),
        wheel: String(Math.round(input.wheel || 0)),
        key: String(input.key || 0),
        modifiers: String(input.modifiers || 0),
        text: String(input.text || ""),
        targets: target
      });
      try {
        const res = await fetch(`${API_BASE}/api/action/remote-input?${params.toString()}`, {
          method: "POST",
          headers: authHeaders()
        });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
      } catch (err) {
        const now = Date.now();
        if (now - remoteLastInputErrorAt > 5000) {
          remoteLastInputErrorAt = now;
          addLog("alert", `Lỗi gửi điều khiển từ xa: ${err.message}`);
        }
      }
    }

    function remotePointFromEvent(ev) {
      const viewport = document.getElementById("rm-viewport");
      const img = document.getElementById("rm-screen-img");
      if (!viewport) return { x: 0, y: 0 };
      const rect = viewport.getBoundingClientRect();
      let left = rect.left;
      let top = rect.top;
      let width = rect.width;
      let height = rect.height;
      if (img && img.style.display !== "none" && img.naturalWidth > 0 && img.naturalHeight > 0) {
        const imageRatio = img.naturalWidth / img.naturalHeight;
        const boxRatio = rect.width / rect.height;
        if (boxRatio > imageRatio) {
          width = rect.height * imageRatio;
          left = rect.left + (rect.width - width) / 2;
        } else {
          height = rect.width / imageRatio;
          top = rect.top + (rect.height - height) / 2;
        }
      }
      const x = width > 0 ? ((ev.clientX - left) / width) * 1000 : 0;
      const y = height > 0 ? ((ev.clientY - top) / height) * 1000 : 0;
      return {
        x: Math.max(0, Math.min(1000, Math.round(x))),
        y: Math.max(0, Math.min(1000, Math.round(y)))
      };
    }

    function queueRemoteMove(point, modifiers) {
      const now = Date.now();
      const elapsed = now - remoteLastMoveAt;
      const send = () => {
        remoteLastMoveAt = Date.now();
        remoteMoveTimer = null;
        const pending = remotePendingMove;
        remotePendingMove = null;
        if (pending) sendRemoteInput({ kind: 1, x: pending.x, y: pending.y, modifiers: pending.modifiers });
      };
      remotePendingMove = { ...point, modifiers };
      if (elapsed >= 40) send();
      else if (!remoteMoveTimer) remoteMoveTimer = setTimeout(send, 40 - elapsed);
    }

    function windowsVirtualKey(ev) {
      if (ev.keyCode) return ev.keyCode;
      const map = {
        Backspace: 8, Tab: 9, Enter: 13, Shift: 16, Control: 17, Alt: 18,
        Pause: 19, CapsLock: 20, Escape: 27, " ": 32, PageUp: 33, PageDown: 34,
        End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40,
        PrintScreen: 44, Insert: 45, Delete: 46, Meta: 91, ContextMenu: 93,
        F1: 112, F2: 113, F3: 114, F4: 115, F5: 116, F6: 117,
        F7: 118, F8: 119, F9: 120, F10: 121, F11: 122, F12: 123,
        NumLock: 144, ScrollLock: 145, ";": 186, "=": 187, ",": 188, "-": 189,
".": 190, "/": 191, "`": 192, "[": 219, "\\": 220, "]": 221, "'": 222
      };
      if (map[ev.key]) return map[ev.key];
      if (/^[a-z0-9]$/i.test(ev.key || "")) return ev.key.toUpperCase().charCodeAt(0);
      return 0;
    }

    function sendRemoteEscape() {
      if (!remoteModalIsOpen()) return;
      sendRemoteInput({ kind: 5, key: 27, modifiers: 0 });
      sendRemoteInput({ kind: 6, key: 27, modifiers: 0 });
      const viewport = document.getElementById("rm-viewport");
      if (viewport && remoteControlActive) viewport.focus();
    }

    function bindRemoteInput() {
      const viewport = document.getElementById("rm-viewport");
      if (!viewport || viewport.dataset.remoteBound === "1") return;
      viewport.dataset.remoteBound = "1";

      viewport.addEventListener("pointermove", (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen()) return;
        queueRemoteMove(remotePointFromEvent(ev), remoteModifiers(ev));
      });
      viewport.addEventListener("pointerdown", (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen()) return;
        ev.preventDefault();
        viewport.focus();
        remotePointerDown = true;
        try { viewport.setPointerCapture(ev.pointerId); } catch (e) {}
        const point = remotePointFromEvent(ev);
        sendRemoteInput({ kind: 2, ...point, button: ev.button || 0, modifiers: remoteModifiers(ev) });
      });
      const pointerUp = (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen() || !remotePointerDown) return;
        ev.preventDefault();
        remotePointerDown = false;
        const point = remotePointFromEvent(ev);
        sendRemoteInput({ kind: 3, ...point, button: ev.button || 0, modifiers: remoteModifiers(ev) });
      };
      viewport.addEventListener("pointerup", pointerUp);
      viewport.addEventListener("pointercancel", pointerUp);
      viewport.addEventListener("wheel", (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen()) return;
        ev.preventDefault();
        const point = remotePointFromEvent(ev);
        const wheel = ev.deltaMode === 1 ? -ev.deltaY * 40 : -ev.deltaY;
        sendRemoteInput({ kind: 4, ...point, wheel, modifiers: remoteModifiers(ev) });
      }, { passive: false });
      viewport.addEventListener("contextmenu", (ev) => {
        if (remoteControlActive && remoteModalIsOpen()) ev.preventDefault();
      });
      viewport.addEventListener("compositionend", (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen() || isEditableTarget(ev.target)) return;
        if (ev.data) sendRemoteInput({ kind: 7, text: ev.data, modifiers: 0 });
      });
      viewport.addEventListener("paste", (ev) => {
        if (!remoteControlActive || !remoteModalIsOpen() || isEditableTarget(ev.target)) return;
        const text = ev.clipboardData && ev.clipboardData.getData("text");
        if (text) {
          ev.preventDefault();
          sendRemoteInput({ kind: 7, text, modifiers: 0 });
        }
      });

      document.addEventListener("keydown", (ev) => {
        if (!remoteModalIsOpen()) return;
        // Never steal typing from teacher-UI fields outside the HD modal.
        if (isEditableTarget(ev.target)) return;
        if (ev.key === "Escape" && !remoteControlActive) {
          ev.preventDefault();
          closeRemoteModal();
          return;
        }
        if (!remoteControlActive) return;
        if (ev.key === "Escape") {
          // Clear, predictable exit. Use "Gửi Esc" to send Esc to student.
          ev.preventDefault();
          closeRemoteModal();
          return;
        }
        const printable = ev.key && ev.key.length === 1 && !ev.ctrlKey && !ev.metaKey && !ev.altKey;
        ev.preventDefault();
        if (printable) {
          remoteTextKeysDown.add(ev.code || ev.key);
          sendRemoteInput({ kind: 7, text: ev.key, modifiers: remoteModifiers(ev) });
          return;
        }
        const key = windowsVirtualKey(ev);
        if (key) sendRemoteInput({ kind: 5, key, modifiers: remoteModifiers(ev) });
      });
      document.addEventListener("keyup", (ev) => {
        if (!remoteModalIsOpen() || !remoteControlActive || isEditableTarget(ev.target)) return;
        if (remoteTextKeysDown.has(ev.code || ev.key)) {
          remoteTextKeysDown.delete(ev.code || ev.key);
          ev.preventDefault();
          return;
        }
        const key = windowsVirtualKey(ev);
        if (key) {
          ev.preventDefault();
          sendRemoteInput({ kind: 6, key, modifiers: remoteModifiers(ev) });
        }
      });
    }

