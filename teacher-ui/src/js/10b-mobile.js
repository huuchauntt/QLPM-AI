    // === Mobile Wi-Fi LAN Pairing, PIN Login & Responsive <=768px UI ===
    const MOBILE_GRID_COLS_KEY = "qlpm_ai_mobile_cols_v1";
    const mobileMediaQuery = window.matchMedia ? window.matchMedia("(max-width: 768px)") : null;
    let mobileGridCols = (() => {
      try {
        const saved = Number(localStorage.getItem(MOBILE_GRID_COLS_KEY));
        return saved === 1 ? 1 : 2;
      } catch (e) {
        return 2;
      }
    })();
    let mobileLanStatusData = null;
    let mobileLanCountdownTimer = null;
    let mobileSelectedIfaceIdx = 0;
    let mobilePinLockTimer = null;
    let mobileAuthPromptShown = false;

    function isMobileViewport() {
      return mobileMediaQuery ? mobileMediaQuery.matches : window.innerWidth <= 768;
    }

    function effectiveGridCols(filtered) {
      if (isMobileViewport()) return mobileGridCols;
      if (gridAutoFit && typeof computeFitCols === "function") {
        return computeFitCols(filtered);
      }
      return gridCols;
    }

    function syncMobileColsButton() {
      const btn = document.getElementById("btn-mobile-cols");
      if (btn) {
        btn.textContent = mobileGridCols === 1 ? "1 cột" : "2 cột";
        btn.title = mobileGridCols === 1
          ? "Đang xem 1 cột trên điện thoại — bấm để chuyển 2 cột"
          : "Đang xem 2 cột trên điện thoại — bấm để chuyển 1 cột";
      }
    }

    function toggleMobileGridCols() {
      mobileGridCols = mobileGridCols === 2 ? 1 : 2;
      try { localStorage.setItem(MOBILE_GRID_COLS_KEY, String(mobileGridCols)); } catch (e) {}
      syncMobileColsButton();
      renderGrid();
    }

    function updateMobileLanDot(enabled) {
      const dot = document.getElementById("mobile-lan-dot");
      if (dot) dot.classList.toggle("on", !!enabled);
    }

    function formatRemainingHms(secs) {
      const s = Math.max(0, Math.floor(Number(secs) || 0));
      const h = Math.floor(s / 3600);
      const m = Math.floor((s % 3600) / 60);
      const rem = s % 60;
      const pad = n => String(n).padStart(2, "0");
      return h > 0 ? `${h}:${pad(m)}:${pad(rem)}` : `${m}:${pad(rem)}`;
    }

    function stopMobileLanCountdown() {
      if (mobileLanCountdownTimer) {
        clearInterval(mobileLanCountdownTimer);
        mobileLanCountdownTimer = null;
      }
    }

    function startMobileLanCountdown() {
      stopMobileLanCountdown();
      mobileLanCountdownTimer = setInterval(() => {
        const modal = document.getElementById("mobile-lan-modal");
        if (!modal || modal.classList.contains("hidden") || !mobileLanStatusData || !mobileLanStatusData.enabled) {
          stopMobileLanCountdown();
          return;
        }
        mobileLanStatusData.remaining_secs = Math.max(0, Number(mobileLanStatusData.remaining_secs || 0) - 1);
        const expEl = document.getElementById("mobile-expiry-text");
        if (expEl) expEl.textContent = `Còn lại: ${formatRemainingHms(mobileLanStatusData.remaining_secs)}`;
        if (mobileLanStatusData.remaining_secs <= 0) {
          stopMobileLanCountdown();
          refreshMobileLanStatus();
        }
      }, 1000);
    }

    function renderMobileLanModal(data) {
      mobileLanStatusData = data || { enabled: false };
      updateMobileLanDot(!!mobileLanStatusData.enabled);
      const offView = document.getElementById("mobile-lan-off-view");
      const onView = document.getElementById("mobile-lan-on-view");
      const statusEl = document.getElementById("mobile-lan-status");
      if (!offView || !onView) return;

      if (!mobileLanStatusData.enabled) {
        offView.classList.remove("hidden");
        onView.classList.add("hidden");
        stopMobileLanCountdown();
        if (statusEl) statusEl.textContent = "";
        return;
      }

      offView.classList.add("hidden");
      onView.classList.remove("hidden");

      const interfaces = Array.isArray(mobileLanStatusData.interfaces) ? mobileLanStatusData.interfaces : [];
      if (mobileSelectedIfaceIdx >= interfaces.length) mobileSelectedIfaceIdx = 0;

      const selectEl = document.getElementById("mobile-ip-select");
      const selectWrap = document.getElementById("mobile-ip-select-wrap");
      if (selectEl && selectWrap) {
        if (interfaces.length > 1) {
          selectWrap.classList.remove("hidden");
          selectEl.innerHTML = interfaces.map((iface, idx) =>
            `<option value="${idx}"${idx === mobileSelectedIfaceIdx ? " selected" : ""}>${escapeHtml(iface.ip)} — ${escapeHtml(iface.url)}</option>`
          ).join("");
        } else {
          selectWrap.classList.add("hidden");
        }
      }

      const activeIface = interfaces[mobileSelectedIfaceIdx] || { ip: "127.0.0.1", url: `http://127.0.0.1:${mobileLanStatusData.port}/`, qr_svg: "" };
      const qrBox = document.getElementById("mobile-qr-box");
      if (qrBox) {
        qrBox.innerHTML = activeIface.qr_svg && activeIface.qr_svg.startsWith("<svg ")
          ? activeIface.qr_svg
          : `<div class="text-xs text-[#64748b] p-3">Không tạo được mã QR</div>`;
      }
      const urlEl = document.getElementById("mobile-url-text");
      if (urlEl) urlEl.textContent = activeIface.url;

      const pinEl = document.getElementById("mobile-pin-display");
      if (pinEl) pinEl.textContent = String(mobileLanStatusData.pin || "------");

      const expEl = document.getElementById("mobile-expiry-text");
      if (expEl) expEl.textContent = `Còn lại: ${formatRemainingHms(mobileLanStatusData.remaining_secs)}`;

      const sessEl = document.getElementById("mobile-sessions-text");
      if (sessEl) sessEl.textContent = `Đang đăng nhập: ${Number(mobileLanStatusData.sessions_count || 0)} thiết bị`;

      const fwBox = document.getElementById("mobile-fw-box");
      const fwText = document.getElementById("mobile-fw-text");
      if (fwBox && fwText) {
        const fwState = String(mobileLanStatusData.firewall_state || "ok");
        if (fwState !== "ok") {
          fwBox.classList.remove("hidden");
          fwText.textContent = mobileLanStatusData.firewall_message || `Tường lửa chưa mở cổng TCP ${mobileLanStatusData.port} cho Điện thoại LAN.`;
        } else {
          fwBox.classList.add("hidden");
        }
      }

      startMobileLanCountdown();
    }

    function selectMobileInterface(idx) {
      mobileSelectedIfaceIdx = Math.max(0, Number(idx) || 0);
      if (mobileLanStatusData) renderMobileLanModal(mobileLanStatusData);
    }

    async function refreshMobileLanStatus() {
      if (IS_MOBILE_LAN) return;
      const statusEl = document.getElementById("mobile-lan-status");
      if (!liveMode || forceDemoPreview) {
        renderMobileLanModal({ enabled: false });
        if (statusEl) statusEl.textContent = "Demo · dữ liệu giả: không tạo QR/PIN thật, không mở cổng Điện thoại LAN trong Demo. Quay lại Live Server để bật thật.";
        return;
      }
      try {
        const data = await fetchJsonWithTimeout(`${API_BASE}/api/mobile/status`, 3000);
        renderMobileLanModal(data);
      } catch (err) {
        if (statusEl) statusEl.textContent = `Không tải được trạng thái: ${err.message || err}`;
      }
    }

    function openMobileLanModal() {
      if (IS_MOBILE_LAN) return;
      closeAllPopups("mobile-lan-modal");
      const modal = document.getElementById("mobile-lan-modal");
      if (!modal) return;
      modal.classList.remove("hidden");
      refreshMobileLanStatus();
    }

    function closeMobileLanModal() {
      stopMobileLanCountdown();
      const modal = document.getElementById("mobile-lan-modal");
      if (modal) modal.classList.add("hidden");
    }

    async function enableMobileLan() {
      if (!liveMode || forceDemoPreview) {
        await showNoticeModal({
          title: "Demo · dữ liệu giả",
          message: "Demo không tạo QR/PIN thật và không mở cổng Điện thoại LAN. Thầy quay lại Live Server trên máy giáo viên rồi bật Kết nối Điện thoại LAN thật.",
        });
        return;
      }
      const ttlSelect = document.getElementById("mobile-ttl-select");
      const ttlMinutes = ttlSelect ? Number(ttlSelect.value) || 120 : 120;
      const statusEl = document.getElementById("mobile-lan-status");
      if (statusEl) statusEl.textContent = "Đang mở cổng Wi-Fi LAN & tạo mã QR…";
      try {
        const res = await fetch(`${API_BASE}/api/mobile/enable`, {
          method: "POST",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify({ ttl_minutes: ttlMinutes }),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
        mobileSelectedIfaceIdx = 0;
        renderMobileLanModal(data);
        if (statusEl) statusEl.textContent = "Đã bật! Dùng camera điện thoại cùng Wi-Fi quét mã QR và nhập mã PIN 6 số.";
        addLog("info", `Đã bật điều khiển Điện thoại LAN (cổng ${data.port})`);
      } catch (err) {
        if (statusEl) statusEl.textContent = `Lỗi bật kết nối: ${err.message || err}`;
      }
    }

    async function disableMobileLan() {
      const ok = await showConfirmModal({
        title: "Ngắt kết nối Điện thoại LAN",
        message: "Tắt cổng Wi-Fi LAN và đăng xuất ngay tất cả điện thoại đang kết nối?",
        confirmText: "Ngắt kết nối",
        danger: true,
      });
      if (!ok) return;
      const statusEl = document.getElementById("mobile-lan-status");
      try {
        const res = await fetch(`${API_BASE}/api/mobile/disable`, {
          method: "POST",
          headers: authHeaders(),
        });
        const data = await res.json().catch(() => ({ enabled: false }));
        renderMobileLanModal(data);
        if (statusEl) statusEl.textContent = "Đã tắt kết nối Điện thoại LAN.";
        addLog("info", "Đã tắt điều khiển Điện thoại LAN");
      } catch (err) {
        if (statusEl) statusEl.textContent = `Lỗi ngắt kết nối: ${err.message || err}`;
      }
    }

    async function rotateMobileLanPin() {
      const ok = await showConfirmModal({
        title: "Đổi mã PIN mới",
        message: "Tạo mã PIN 6 số mới? Các điện thoại đang đăng nhập sẽ phải nhập lại mã PIN mới.",
        confirmText: "Đổi PIN",
      });
      if (!ok) return;
      const statusEl = document.getElementById("mobile-lan-status");
      try {
        const res = await fetch(`${API_BASE}/api/mobile/rotate-pin`, {
          method: "POST",
          headers: authHeaders(),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
        renderMobileLanModal(data);
        if (statusEl) statusEl.textContent = "Đã đổi mã PIN mới và ngắt các phiên cũ.";
      } catch (err) {
        if (statusEl) statusEl.textContent = `Lỗi đổi PIN: ${err.message || err}`;
      }
    }

    async function repairMobileFirewall() {
      const btn = document.getElementById("btn-mobile-fw-repair");
      const statusEl = document.getElementById("mobile-lan-status");
      if (btn) btn.disabled = true;
      if (statusEl) statusEl.textContent = "Đang mở cổng tường lửa Windows (bấm Yes nếu hiện UAC)…";
      try {
        const res = await fetch(`${API_BASE}/api/mobile/firewall-repair`, {
          method: "POST",
          headers: authHeaders(),
        });
        const data = await res.json().catch(() => ({}));
        const msg = data.message || data.error || (res.ok ? "Đã xử lý tường lửa." : `HTTP ${res.status}`);
        if (statusEl) statusEl.textContent = msg;
        if (mobileLanStatusData) {
          mobileLanStatusData.firewall_state = data.firewall_state || mobileLanStatusData.firewall_state;
          mobileLanStatusData.firewall_message = data.firewall_message || mobileLanStatusData.firewall_message;
          renderMobileLanModal(mobileLanStatusData);
        }
        await showNoticeModal({ title: data.ok ? "Đã mở cổng tường lửa Mobile" : "Chưa mở được tường lửa Mobile", message: msg });
      } catch (err) {
        if (statusEl) statusEl.textContent = `Lỗi mở tường lửa: ${err.message || err}`;
      } finally {
        if (btn) btn.disabled = false;
      }
    }

    async function copyMobileLanUrl() {
      const urlEl = document.getElementById("mobile-url-text");
      const url = urlEl ? urlEl.textContent.trim() : "";
      if (!url) return;
      const statusEl = document.getElementById("mobile-lan-status");
      try {
        if (navigator.clipboard && navigator.clipboard.writeText) {
          await navigator.clipboard.writeText(url);
        } else {
          const ta = document.createElement("textarea");
          ta.value = url;
          document.body.appendChild(ta);
          ta.select();
          document.execCommand("copy");
          ta.remove();
        }
        if (statusEl) statusEl.textContent = `Đã sao chép địa chỉ: ${url}`;
      } catch (e) {
        if (statusEl) statusEl.textContent = `Thầy tự sao chép địa chỉ: ${url}`;
      }
    }

    // --- Mobile PIN login screen (served on Mobile Wi-Fi LAN only) ---
    function stopMobilePinLockTimer() {
      if (mobilePinLockTimer) {
        clearInterval(mobilePinLockTimer);
        mobilePinLockTimer = null;
      }
    }

    function showMobilePinOverlay(message = "") {
      const overlay = document.getElementById("mobile-pin-overlay");
      const errEl = document.getElementById("mobile-pin-error");
      const input = document.getElementById("mobile-pin-input");
      const btn = document.getElementById("mobile-pin-submit");
      if (!overlay) return;
      mobileAuthPromptShown = true;
      closeMobileDrawer();
      overlay.classList.remove("hidden");
      if (errEl) errEl.textContent = message || "";
      if (btn) btn.disabled = false;
      if (input) {
        input.value = "";
        setTimeout(() => { try { input.focus(); } catch (e) {} }, 60);
      }
    }

    function hideMobilePinOverlay() {
      stopMobilePinLockTimer();
      mobileAuthPromptShown = false;
      const overlay = document.getElementById("mobile-pin-overlay");
      if (overlay) overlay.classList.add("hidden");
    }

    function handleMobileUnauthorized() {
      if (!IS_MOBILE_LAN) return;
      clearApiToken();
      liveMode = false;
      serverInfo = null;
      if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
      if (typeof resetBroadcastStatusInactive === "function") resetBroadcastStatusInactive();
      stopReconnect();
      closeRemoteModal(true);
      if (!mobileAuthPromptShown) {
        showMobilePinOverlay("Phiên đăng nhập đã hết hạn hoặc máy giáo viên đã đổi mã PIN. Vui lòng nhập lại.");
      }
    }

    async function submitMobilePin(ev) {
      if (ev) ev.preventDefault();
      const input = document.getElementById("mobile-pin-input");
      const errEl = document.getElementById("mobile-pin-error");
      const btn = document.getElementById("mobile-pin-submit");
      const pin = input ? String(input.value || "").replace(/\D/g, "").slice(0, 6) : "";
      if (input) input.value = pin;
      if (pin.length !== 6) {
        if (errEl) errEl.textContent = "Vui lòng nhập đủ 6 chữ số mã PIN trên màn hình máy giáo viên.";
        return;
      }
      if (btn) btn.disabled = true;
      if (errEl) errEl.textContent = "Đang xác thực…";
      try {
        const res = await fetch(`${API_BASE}/api/mobile/login`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ pin }),
        });
        const data = await res.json().catch(() => ({}));
        if (res.ok && data.ok && data.token) {
          setApiToken(data.token);
          hideMobilePinOverlay();
          probeServerConnection(true);
          return;
        }
        if (res.status === 429 && data.retry_after_secs) {
          let remain = Number(data.retry_after_secs) || 300;
          stopMobilePinLockTimer();
          const renderLock = () => {
            if (errEl) errEl.textContent = `Nhập sai quá 5 lần. Thử lại sau ${formatRemainingHms(remain)}.`;
            if (btn) btn.disabled = remain > 0;
          };
          renderLock();
          mobilePinLockTimer = setInterval(() => {
            remain -= 1;
            if (remain <= 0) {
              stopMobilePinLockTimer();
              if (errEl) errEl.textContent = "Đã hết thời gian tạm khóa. Vui lòng nhập lại mã PIN.";
              if (btn) btn.disabled = false;
            } else {
              renderLock();
            }
          }, 1000);
          return;
        }
        if (errEl) errEl.textContent = data.error || `Đăng nhập thất bại (HTTP ${res.status}).`;
        if (input) { input.select(); input.focus(); }
        if (btn) btn.disabled = false;
      } catch (err) {
        if (errEl) errEl.textContent = `Không kết nối được máy giáo viên: ${err.message || err}`;
        if (btn) btn.disabled = false;
      }
    }

    async function logoutMobileLan() {
      if (!IS_MOBILE_LAN) return;
      try {
        await fetch(`${API_BASE}/api/mobile/logout`, { method: "POST", headers: authHeaders() });
      } catch (e) {}
      clearApiToken();
      liveMode = false;
      serverInfo = null;
      if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
      if (typeof resetBroadcastStatusInactive === "function") resetBroadcastStatusInactive();
      stopReconnect();
      closeRemoteModal(true);
      closeMobileDrawer();
      showMobilePinOverlay("Đã đăng xuất.");
    }

    // --- Mobile slide-over drawer (<=768px) ---
    function openMobileDrawer() {
      const drawer = document.getElementById("mobile-drawer");
      const backdrop = document.getElementById("mobile-drawer-backdrop");
      if (!drawer || !backdrop) return;
      syncMobileDrawerUI();
      backdrop.classList.add("open");
      drawer.classList.add("open");
    }

    function closeMobileDrawer() {
      const drawer = document.getElementById("mobile-drawer");
      const backdrop = document.getElementById("mobile-drawer-backdrop");
      if (drawer) drawer.classList.remove("open");
      if (backdrop) backdrop.classList.remove("open");
    }

    function toggleMobileDrawer() {
      const drawer = document.getElementById("mobile-drawer");
      if (drawer && drawer.classList.contains("open")) closeMobileDrawer();
      else openMobileDrawer();
    }

    function mobileQuickFilter(statusKey) {
      document.querySelectorAll(".status-filter").forEach(i => {
        i.checked = statusKey === "all" ? false : (i.value === statusKey);
      });
      syncMobileDrawerUI();
      renderGrid();
    }

    function mobileSelectRow(rowVal) {
      const sel = document.getElementById("row-select");
      if (sel) sel.value = rowVal || "all";
      renderGrid();
    }

    function syncMobileDrawerUI() {
      const scopeEl = document.getElementById("mobile-drawer-scope");
      if (scopeEl && typeof commandScopeText === "function") {
        scopeEl.textContent = `Phạm vi: ${commandScopeText()}`;
      }
      const roomsBox = document.getElementById("mobile-rooms-list");
      if (roomsBox && Array.isArray(roomsState)) {
        roomsBox.innerHTML = roomsState.length
          ? roomsState.map(r => `<button type="button" class="mobile-chip${r.active ? " active" : ""}" data-mobile-room-id="${escapeHtml(r.id)}">${escapeHtml(r.name)}${r.active ? " ✓" : ""}</button>`).join("")
          : `<span class="text-xs text-[#64748b]">Chưa có hồ sơ phòng.</span>`;
        roomsBox.querySelectorAll("[data-mobile-room-id]").forEach(btn => {
          btn.onclick = () => {
            const room = roomsState.find(x => x.id === btn.dataset.mobileRoomId);
            if (room) {
              closeMobileDrawer();
              selectRoomProfile(room);
            }
          };
        });
      }
      const checked = Array.from(document.querySelectorAll(".status-filter:checked")).map(i => i.value);
      const activeKey = checked.length === 1 ? checked[0] : (checked.length === 0 ? "all" : "");
      document.querySelectorAll("#mobile-filter-chips [data-mfilter]").forEach(btn => {
        btn.classList.toggle("active", btn.dataset.mfilter === activeKey);
      });
      const mRowSel = document.getElementById("mobile-row-select");
      const dRowSel = document.getElementById("row-select");
      if (mRowSel && dRowSel) {
        mRowSel.innerHTML = dRowSel.innerHTML;
        mRowSel.value = dRowSel.value || "all";
      }
      const logoutWrap = document.getElementById("mobile-drawer-logout-wrap");
      if (logoutWrap) logoutWrap.classList.toggle("hidden", !IS_MOBILE_LAN);
    }

    async function remoteQuickAction(action) {
      const s = stations.find(x => x.uid === inspectedUid);
      if (!s || !s.machineId || !liveMode || forceDemoPreview) return;
      const target = encodeURIComponent(s.machineId);
      try {
        if (action === "lock") await postApi(`/api/action/lock?targets=${target}`);
        else if (action === "unlock") await postApi(`/api/action/unlock?targets=${target}`);
        else if (action === "hand-clear") await postApi(`/api/action/hand-clear?targets=${target}`);
        addLog("info", `Đã gửi lệnh ${action} tới ${stationNumberLabel(s)}`);
        pollSingleRemoteStation(s.machineId);
      } catch (err) {
        addLog("alert", `Lỗi gửi lệnh: ${err.message || err}`);
      }
    }

    if (mobileMediaQuery) {
      const onMqChange = () => {
        syncMobileColsButton();
        if (!isMobileViewport()) closeMobileDrawer();
        renderGrid();
      };
      if (mobileMediaQuery.addEventListener) mobileMediaQuery.addEventListener("change", onMqChange);
      else if (mobileMediaQuery.addListener) mobileMediaQuery.addListener(onMqChange);
    }
