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
      profile: "slide",
      current_fps: 10,
      jpeg_quality: 64,
      max_width: 1280,
      max_height: 720,
      adaptive_level: 0,
      machines: [],
      audio_enabled: false,
      audio_active: false,
      audio_error: "",
      audio_packets_sent: 0,
      audio_packets_dropped: 0,
      codec: "jpeg",
      codec_error: "",
      bitrate_kbps: 0,
      h264_count: 0,
      jpeg_fallback_count: 0,
      bytes_sent: 0,
      h264_bytes_sent: 0,
      jpeg_bytes_sent: 0,
      keyframes_sent: 0,
    };
    // Mẫu bytes_sent lần poll trước để ước lượng Mbps hình thực tế.
    let broadcastBytesSample = null;
    let broadcastBusy = false;
    let broadcastPollTimer = null;
    let demoBroadcastStopped = false;

    // Chuỗi trạng thái tiếng ngắn cho thanh đang chiếu / hộp thoại.
    function broadcastProfileText() {
      if (broadcastStatus.profile === "h264") {
        return broadcastStatus.codec === "h264" ? "H.264" : "H.264 → JPEG dự phòng";
      }
      return broadcastStatus.profile === "video" ? "Video mượt (JPEG)" : "Slide";
    }

    function broadcastAudioStatusText() {
      if (!broadcastStatus.active) return "";
      if (broadcastStatus.audio_error) return `tiếng lỗi: ${broadcastStatus.audio_error}`;
      if (broadcastStatus.audio_active) return "có tiếng kèm hình";
      if (broadcastStatus.audio_enabled) return "đang mở tiếng...";
      return "không kèm tiếng";
    }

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

    function syncBroadcastProfile() {
      const input = document.querySelector('input[name="bc-profile"]:checked');
      const profile = input ? input.value : "slide";
      const sel = document.getElementById("bc-fps-select");
      if (!sel) return profile;
      const prev = Number(sel.value || 0);
      const options = profile === "h264"
        ? [[24, "24 fps (H.264, khuyến nghị)"], [30, "30 fps (H.264, mượt nhất)"]]
        : profile === "video"
          ? [[15, "15 fps (Video JPEG, nhẹ mạng hơn)"], [18, "18 fps (Video JPEG, khuyến nghị)"], [20, "20 fps (Video JPEG, mượt nhất)"]]
          : [[8, "8 fps (Tiết kiệm băng thông)"], [10, "10 fps (Khuyến nghị)"], [12, "12 fps (Mượt hơn)"]];
      sel.innerHTML = options.map(([v, label]) => `<option value="${v}">${label}</option>`).join("");
      sel.value = String(options.some(([v]) => v === prev) ? prev : (profile === "h264" ? 24 : profile === "video" ? 18 : 10));
      return profile;
    }

    function syncBroadcastScopeText() {
      const el = document.getElementById("bc-scope-text");
      if (!el) return;
      const scope = broadcastScopePayload();
      const demoBc = !liveMode || forceDemoPreview;
      if (broadcastTab === "student") {
        el.textContent = `${demoBc ? "Demo · dữ liệu giả · " : ""}Phạm vi nhận: ${scope.label} (tự động loại trừ máy học sinh nguồn đang chiếu).`;
      } else {
        el.textContent = `${demoBc ? "Demo · dữ liệu giả · " : ""}Phạm vi nhận: ${scope.label}.`;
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
        const demoSuffix = (!liveMode || forceDemoPreview) ? " · mẫu" : "";
        const label = num ? `Máy ${num} · ${stationDisplayName(s)} (${s.machineId}${demoSuffix})` : `${s.id || s.machineId} · ${stationDisplayName(s)}${demoSuffix}`;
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
        sel.innerHTML = `<option value="0">Màn hình 1 (Chính) · Demo · dữ liệu giả</option>`;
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
      setBroadcastStatusText((!liveMode || forceDemoPreview)
        ? "Demo · dữ liệu giả: trạng thái chiếu mẫu, không chiếu thật tới máy học sinh." : "", (!liveMode || forceDemoPreview));
    }

    function openBroadcastModal(kind = "teacher") {
      closeAllPopups("broadcast-modal");
      const modal = document.getElementById("broadcast-modal");
      if (!modal) return;
      modal.classList.remove("hidden");
      switchBroadcastTab(kind);
      syncBroadcastProfile();
      applyBroadcastStatus(broadcastStatus);
      if (!liveMode || forceDemoPreview) {
        if (!broadcastStatus.active && !demoBroadcastStopped) seedDemoBroadcast();
        setBroadcastStatusText("Demo · dữ liệu giả: đang hiện trạng thái chiếu mẫu (thanh Đang chiếu, codec, tiếng, thống kê); không chiếu thật tới máy học sinh.", true);
      }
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
        profile: String(snap.profile || "slide"),
        current_fps: Number(snap.current_fps || snap.fps || 10),
        jpeg_quality: Number(snap.jpeg_quality || 64),
        max_width: Number(snap.max_width || 1280),
        max_height: Number(snap.max_height || 720),
        adaptive_level: Number(snap.adaptive_level || 0),
        machines: Array.isArray(snap.machines) ? snap.machines : [],
        audio_enabled: !!snap.audio_enabled,
        audio_active: !!snap.audio_active,
        audio_error: String(snap.audio_error || ""),
        audio_packets_sent: Number(snap.audio_packets_sent || 0),
        audio_packets_dropped: Number(snap.audio_packets_dropped || 0),
        codec: String(snap.codec || "jpeg"),
        codec_error: String(snap.codec_error || ""),
        bitrate_kbps: Number(snap.bitrate_kbps || 0),
        h264_count: Number(snap.h264_count || 0),
        jpeg_fallback_count: Number(snap.jpeg_fallback_count || 0),
        bytes_sent: Number(snap.bytes_sent || 0),
        h264_bytes_sent: Number(snap.h264_bytes_sent || 0),
        jpeg_bytes_sent: Number(snap.jpeg_bytes_sent || 0),
        keyframes_sent: Number(snap.keyframes_sent || 0),
      };

      // Đang chiếu thì tự làm mới trạng thái (fps, rớt khung, tiếng/lỗi
      // tiếng xuất hiện sau khi mở thiết bị) mà không cần mở lại hộp thoại.
      if (broadcastStatus.active && liveMode && !forceDemoPreview && !broadcastPollTimer) {
        broadcastPollTimer = setInterval(refreshBroadcastStatus, 2500);
      } else if (!broadcastStatus.active && broadcastPollTimer) {
        clearInterval(broadcastPollTimer);
        broadcastPollTimer = null;
      }

      const isActive = broadcastStatus.active;
      const bar = document.getElementById("broadcast-live-bar");
      const barText = document.getElementById("broadcast-live-text");
      if (bar) bar.classList.toggle("hidden", !isActive);
      if (barText && isActive) {
        const modeTxt = broadcastStatus.mode === 2 ? "Cửa sổ thu phóng" : "Toàn màn hình (Khóa phím/chuột)";
        const counts = `${broadcastStatus.compatible_count}/${broadcastStatus.target_count} máy tương thích`;
        const codecCounts = broadcastStatus.profile === "h264"
          ? ` · H.264 ${broadcastStatus.h264_count} máy, JPEG dự phòng ${broadcastStatus.jpeg_fallback_count} máy${broadcastStatus.bitrate_kbps ? ` · ${(broadcastStatus.bitrate_kbps / 1000).toFixed(1).replace(".", ",")} Mbps/máy` : ""}` : "";
        barText.textContent = `Đang chiếu: ${broadcastStatus.label || "Màn hình GV"} · ${modeTxt} · ${broadcastProfileText()} · ${counts}${codecCounts} · ${broadcastStatus.current_fps} fps · rớt ${broadcastStatus.frames_dropped} · ${broadcastAudioStatusText()}`;
      }

      const btnT = document.getElementById("btn-broadcast-teacher");
      const btnS = document.getElementById("btn-broadcast-student");
      if (btnT) btnT.classList.toggle("active", isActive && broadcastStatus.kind !== "student");
      if (btnS) btnS.classList.toggle("active", isActive && broadcastStatus.kind === "student");
      // Compact state on the Trình chiếu menu button itself, so the
      // teacher sees broadcasting is on without a permanent status row;
      // the full bar (with Dừng chiếu) only appears while active.
      const menuBtn = document.getElementById("btn-broadcast-menu");
      if (menuBtn) {
        menuBtn.classList.toggle("active", isActive);
        menuBtn.title = isActive
          ? `Đang chiếu: ${broadcastStatus.label || "Màn hình GV"} — bấm Dừng chiếu trên thanh đỏ để dừng`
          : "Trình chiếu: chiếu màn hình giáo viên hoặc chiếu bài của một học sinh cho cả lớp xem";
      }
      const menuLabel = document.getElementById("btn-broadcast-menu-label");
      if (menuLabel) menuLabel.textContent = isActive ? "Đang chiếu" : "Trình chiếu";
      const menuStatus = document.getElementById("menu-broadcast-status");
      if (menuStatus) {
        menuStatus.classList.toggle("hidden", !isActive);
        if (isActive) {
          menuStatus.textContent = `Đang chiếu: ${broadcastStatus.label || "Màn hình GV"} · ${broadcastStatus.compatible_count}/${broadcastStatus.target_count} máy · Dừng ở thanh đỏ phía trên lưới.`;
        }
      }

      const modalStop = document.getElementById("bc-btn-stop");
      if (modalStop) modalStop.classList.toggle("hidden", !isActive);

      const mStop = document.getElementById("mobile-bc-stop-btn");
      if (mStop) mStop.classList.toggle("hidden", !isActive);

      const stats = document.getElementById("bc-stats-note");
      if (stats) {
        if (isActive) {
          const worst = broadcastStatus.machines.filter(m => Number(m.dropped || 0) > 0).slice(0, 3)
            .map(m => `${m.machine_id} (${String(m.codec || "jpeg").toUpperCase()}): rớt ${m.dropped}`).join(" · ");
          const adapt = (broadcastStatus.profile === "video" || broadcastStatus.profile === "h264") && broadcastStatus.adaptive_level > 0
            ? ` Đang tự hạ chất lượng bậc ${broadcastStatus.adaptive_level} (${broadcastStatus.current_fps} fps, ${broadcastStatus.max_width}×${broadcastStatus.max_height}${broadcastStatus.bitrate_kbps ? `, ${broadcastStatus.bitrate_kbps} kbps/máy` : ""}).` : "";
          let mbpsTxt = "";
          const nowMs = Date.now();
          if (broadcastBytesSample && broadcastBytesSample.bytes <= broadcastStatus.bytes_sent && nowMs > broadcastBytesSample.at) {
            const mbps = ((broadcastStatus.bytes_sent - broadcastBytesSample.bytes) * 8) / ((nowMs - broadcastBytesSample.at) / 1000) / 1000000;
            if (Number.isFinite(mbps) && mbps >= 0) mbpsTxt = ` Băng thông hình thực tế khoảng ${mbps.toFixed(1).replace(".", ",")} Mbps (toàn phòng).`;
          }
          broadcastBytesSample = { bytes: broadcastStatus.bytes_sent, at: nowMs };
          stats.textContent = `Khung đã gửi ${broadcastStatus.frames_sent}, rớt ${broadcastStatus.frames_dropped}.${adapt}${mbpsTxt}${worst ? " Máy rớt nhiều: " + worst + "." : ""}`;
          stats.classList.remove("hidden");
        } else {
          stats.classList.add("hidden");
          broadcastBytesSample = null;
        }
      }

      const codecNote = document.getElementById("bc-codec-note");
      if (codecNote) {
        if (isActive && broadcastStatus.profile === "h264") {
          codecNote.textContent = broadcastStatus.codec === "h264"
            ? `H.264: ${broadcastStatus.h264_count} máy nhận H.264, ${broadcastStatus.jpeg_fallback_count} máy nhận JPEG dự phòng (máy cũ/thiếu bộ giải mã hoặc đang chờ khung khóa) · ${broadcastStatus.current_fps} fps${broadcastStatus.bitrate_kbps ? ` · ${(broadcastStatus.bitrate_kbps / 1000).toFixed(1).replace(".", ",")} Mbps/máy` : ""}.`
            : `H.264 không dùng được trong phiên này, đang chiếu JPEG dự phòng cho ${broadcastStatus.jpeg_fallback_count} máy.${broadcastStatus.codec_error ? " " + broadcastStatus.codec_error : ""}`;
          codecNote.className = "text-xs font-semibold rounded-lg px-2.5 py-2 border " + (broadcastStatus.codec === "h264"
            ? "text-[#0f4c5c] bg-[#f0f8fa] border-[#cde3e9]"
            : "text-[#92400e] bg-[#fffbeb] border-[#fcd34d]");
          codecNote.classList.remove("hidden");
        } else {
          codecNote.classList.add("hidden");
        }
      }

      const audioNote = document.getElementById("bc-audio-note");
      if (audioNote) {
        if (isActive && (broadcastStatus.audio_enabled || broadcastStatus.audio_error)) {
          audioNote.textContent = broadcastStatus.audio_error
            ? `Âm thanh kèm hình chiếu: ${broadcastStatus.audio_error} Hình chiếu vẫn đang chạy.`
            : `Âm thanh kèm hình chiếu: ${broadcastStatus.audio_active ? "đang phát tiếng máy giáo viên tới máy học sinh" : "đang mở thiết bị tiếng"} · gói tiếng đã gửi ${broadcastStatus.audio_packets_sent}, bỏ ${broadcastStatus.audio_packets_dropped} (máy chậm tự bỏ gói tiếng, không kéo chậm hình).`;
          audioNote.className = "text-xs font-semibold rounded-lg px-2.5 py-2 border " + (broadcastStatus.audio_error
            ? "text-[#92400e] bg-[#fffbeb] border-[#fcd34d]"
            : "text-[#0f4c5c] bg-[#f0f8fa] border-[#cde3e9]");
          audioNote.classList.remove("hidden");
        } else {
          audioNote.classList.add("hidden");
        }
      }
      const audioCheckbox = document.getElementById("bc-audio-checkbox");
      if (audioCheckbox && isActive && broadcastStatus.kind !== "student") {
        audioCheckbox.checked = !!broadcastStatus.audio_enabled;
      }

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

    // Local display reset only (Demo preview / server drop / mobile
    // session end): hides the "Đang chiếu" bar and stops status polling
    // without claiming the real broadcast was stopped. Returning to
    // Live re-reads the true status from the server.
    function resetBroadcastStatusInactive() {
      applyBroadcastStatus({ active: false });
    }
    function demoBroadcastStatus(kind = "teacher") {
      const profile = typeof syncBroadcastProfile === "function" ? syncBroadcastProfile() : "h264";
      const fpsSel = document.getElementById("bc-fps-select");
      const fps = Number((fpsSel && fpsSel.value) || (profile === "h264" ? 24 : profile === "video" ? 18 : 10));
      const audio = kind === "teacher" && !!(document.getElementById("bc-audio-checkbox") || {}).checked;
      return {
        active: true, kind, mode: 1, monitor_index: 0,
        source_machine_id: kind === "student" ? "MAY03" : "",
        label: kind === "student" ? "[Demo] Bài mẫu Máy 03 (dữ liệu giả)" : "[Demo] Màn hình GV mẫu (dữ liệu giả)",
        fps, current_fps: fps, target_count: 37, compatible_count: 36, unsupported_count: 1,
        frames_sent: 12480, frames_dropped: 18, profile,
        jpeg_quality: 72, max_width: 1280, max_height: 720, adaptive_level: 0,
        machines: [{ machine_id: "MAY14 (mẫu)", codec: "jpeg", dropped: 7 }, { machine_id: "MAY27 (mẫu)", codec: "h264", dropped: 4 }],
        audio_enabled: audio, audio_active: audio, audio_error: "",
        audio_packets_sent: audio ? 8420 : 0, audio_packets_dropped: audio ? 12 : 0,
        codec: profile === "h264" ? "h264" : "jpeg", codec_error: "",
        bitrate_kbps: profile === "h264" ? 2400 : 0,
        h264_count: profile === "h264" ? 34 : 0,
        jpeg_fallback_count: profile === "h264" ? 2 : 36,
        bytes_sent: 188743680, h264_bytes_sent: 150994944, jpeg_bytes_sent: 37748736, keyframes_sent: 520,
      };
    }
    function seedDemoBroadcast() {
      demoBroadcastStopped = false;
      applyBroadcastStatus(demoBroadcastStatus("teacher"));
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
        demoBroadcastStopped = false;
        applyBroadcastStatus(demoBroadcastStatus(broadcastTab));
        setBroadcastStatusText("[Demo] Đã mô phỏng bắt đầu chiếu mẫu tới 36/37 máy mẫu; không chiếu thật.", true);
        addLog("info", "[Demo] Đã mô phỏng bắt đầu trình chiếu mẫu; không gửi hình tới máy thật");
        closeBroadcastModal();
        return;
      }
      const modeInput = document.querySelector('input[name="bc-mode"]:checked');
      const mode = modeInput ? modeInput.value : "locked";
      const profile = syncBroadcastProfile();
      const fpsSel = document.getElementById("bc-fps-select");
      const fps = Number((fpsSel && fpsSel.value) || (profile === "h264" ? 24 : profile === "video" ? 18 : 10));
      const scope = broadcastScopePayload();

      const audioCheckbox = document.getElementById("bc-audio-checkbox");
      const payload = {
        kind: broadcastTab,
        mode,
        profile,
        fps: String(fps),
        targets: scope.targets,
        // Tiếng chỉ kèm chiếu màn hình giáo viên; mặc định tắt.
        audio: broadcastTab === "teacher" && !!(audioCheckbox && audioCheckbox.checked),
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
          if (data.exam_blocker && typeof refreshExamGuard === "function") refreshExamGuard();
          setBroadcastStatusText(data.error || `Không bắt đầu chiếu được (HTTP ${res.status}).`, true);
          return;
        }
        if (Number(data.skipped_exam || 0) > 0 && data.message) addLog("alert", ` ${data.message}`);
        applyBroadcastStatus(data);
        addLog("info", `Bắt đầu chiếu: ${data.label || "Màn hình GV"} (${broadcastProfileText()}, ${data.compatible_count}/${data.target_count} máy tương thích, ${data.fps} fps, ${broadcastAudioStatusText()})`);
        setBroadcastStatusText(`Đang chiếu tới ${data.compatible_count}/${data.target_count} máy tương thích · ${broadcastAudioStatusText()}.`, !!data.audio_error);
        closeBroadcastModal();
      } catch (err) {
        setBroadcastStatusText(`Lỗi kết nối máy chủ: ${err.message}`, true);
      } finally {
        broadcastBusy = false;
        if (startBtn) startBtn.disabled = false;
        if (typeof applyExamGuardUI === "function") applyExamGuardUI();
      }
    }

    async function stopBroadcast() {
      if (broadcastBusy) return;
      if (!liveMode || forceDemoPreview) {
        demoBroadcastStopped = true;
        applyBroadcastStatus({ active: false });
        setBroadcastStatusText("[Demo] Đã dừng chiếu mẫu; phiên chiếu thật ở nền (nếu có) không bị chạm tới.", true);
        addLog("info", "[Demo] Đã dừng trình chiếu mẫu; không dừng phiên thật ở nền");
        return;
      }
      if (!liveMode) {
        // No server behind this UI (pure Demo/offline): just clear the
        // local display. But with liveMode on — even while previewing
        // Demo — a real broadcast may be running on the server, so
        // Dừng chiếu must call the API instead of fake-stopping locally.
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
        const data = await res.json().catch(() => ({}));
        if (!res.ok || data.ok === false) {
          // Keep the bar + Dừng chiếu visible and resync from the server
          // instead of hiding them while broadcasting may still run.
          setBroadcastStatusText(`Không dừng chiếu được: ${data.error || `HTTP ${res.status}`}. Thầy bấm Dừng chiếu lại.`, true);
          addLog("alert", `Không dừng chiếu được: ${data.error || `HTTP ${res.status}`}`);
          refreshBroadcastStatus();
          return;
        }
        applyBroadcastStatus(Object.keys(data).length ? data : { active: false });
        addLog("info", "Đã dừng chiếu màn hình");
        setBroadcastStatusText("Đã dừng chiếu.");
      } catch (err) {
        setBroadcastStatusText(`Không dừng chiếu được: ${err.message}`, true);
      } finally {
        broadcastBusy = false;
      }
    }
