    let selectedUids = new Set();
    let selectAllExplicit = false;
    // No machine is inspected until the teacher actually clicks/selects
    // one: defaulting to stations[0] made the inspector (and anything
    // keyed off inspectedUid) silently point at a machine never chosen.
    let inspectedUid = "";
    let inspectedId = "";
    let viewMode = "grouped"; // 'grouped' | 'flat'
    // Grid column count (3-10), adjusted by slider or by typing a number
    // in the status bar and remembered across reloads. Default 4.
    const GRID_COLS_KEY = "qlpm_ai_grid_cols_v1";
    const GRID_COLS_MIN = 3;
    const GRID_COLS_MAX = 10;
    function clampGridCols(value) {
      const n = Math.round(Number(value));
      if (!Number.isFinite(n)) return 4;
      return Math.min(GRID_COLS_MAX, Math.max(GRID_COLS_MIN, n));
    }
    let gridCols = (() => {
      try {
        const saved = localStorage.getItem(GRID_COLS_KEY);
        return saved === null ? 4 : clampGridCols(saved);
      } catch (e) { return 4; }
    })();
    // "Vừa cả phòng" (mặc định): tự chọn số cột theo số máy + chiều cao
    // màn hình để 32-40 máy hiện trọn không cuộn ở 1366x768. Kéo thanh
    // trượt / nhập số cột / bấm 40 máy = chỉnh tay; bấm Vừa cả phòng
    // để quay lại tự động. Lựa chọn được ghi nhớ.
    const GRID_FIT_KEY = "qlpm_ai_grid_fit_v1";
    let gridAutoFit = (() => {
      try { return localStorage.getItem(GRID_FIT_KEY) !== "manual"; }
      catch (e) { return true; }
    })();
    let focusMode = false;
    // Exam collect: when on, collect sends exam=1 and the server deletes
    // the collected work on the student PC after saving + verifying it.
    // Session-only (default off) so it is never left on by accident.
    let examCollect = false;
    let usbBusy = false;
    const seenUsbErrorKeys = new Set();
    // Teacher-chosen send/collect folders (remembered by the server).
    let filePaths = { send_dir: "", collect_dir: "" };
    // What happens on the student PC after a send: "none" = only copy the
    // file, "folder" = open the folder containing it, "file" = open the
    // file itself (the old behaviour, hence the default). Remembered.
    const SEND_OPEN_KEY = "qlpm_ai_send_open_mode_v1";
    let sendOpenMode = (() => {
      try {
        const saved = localStorage.getItem(SEND_OPEN_KEY);
        return ["none", "folder", "file"].includes(saved) ? saved : "file";
      } catch (e) { return "file"; }
    })();
    function sendOpenLabel(mode = sendOpenMode) {
      return mode === "none" ? "Chỉ gửi"
        : mode === "folder" ? "Gửi và mở thư mục chứa file"
        : "Gửi và mở file";
    }
    function sendOpenSuffix(mode = sendOpenMode) {
      return mode === "none" ? "chỉ gửi, không tự mở gì trên máy học sinh"
        : mode === "folder" ? "gửi xong mở thư mục chứa file trên máy học sinh"
        : "gửi xong tự mở file trên máy học sinh";
    }
    function setSendOpenMode(mode) {
      if (!["none", "folder", "file"].includes(mode)) return;
      sendOpenMode = mode;
      try { localStorage.setItem(SEND_OPEN_KEY, mode); } catch (e) {}
      sendFilesRenderKey = ""; // file-row tooltips mention the open mode
      updateFilesPanel();
    }
    let sendFilesRenderKey = "";
    function syncSendOpenUI() {
      document.querySelectorAll('input[name="send-open-mode"]').forEach(radio => {
        radio.checked = radio.value === sendOpenMode;
        const label = radio.closest(".send-open-option");
        if (label) label.classList.toggle("on", radio.checked);
      });
    }
    let sendFiles = [];
    let sendFilesState = "idle"; // idle | loading | ok | error | offline
    let sendFilesError = "";
    let pathsBusy = false;
    let remoteControlActive = false;
    let draggedUid = null;
    let lastClickedUid = "";
    const machineNumberDrafts = {}; // uid -> unsaved text in the card editor (survives poll re-renders)
    let editingNumberUid = ""; // card whose machine-number editor is open ("" = none; editor is hidden by default)
    const CLASS_RULE_KEYS = ["internet_lock", "app_lock", "sensitive_keywords", "coccoc_lock"];
    const CLASS_RULE_LABELS = {
      internet_lock: "Khóa Internet",
      app_lock: "SafeGuard (chặn phần mềm cấm, giả lập & game)",
      sensitive_keywords: "Chặn nội dung nhạy cảm (từ khóa 18+/bạo lực)",
      coccoc_lock: "Khóa Cốc Cốc chạy nền (TikTok/Sidebar/PiP)"
    };
    // Short forms for the small badges on machine cards (full wording is
    // in the badge tooltip and in the "Khoa phan mem & noi dung" panel).
    const CLASS_RULE_SHORT_LABELS = {
      internet_lock: "Khóa Internet",
      app_lock: "SafeGuard",
      sensitive_keywords: "Chặn từ khóa nhạy cảm",
      coccoc_lock: "Cốc Cốc khóa nền"
    };
    // SafeGuard rules are locked by default: app/emulator/game lock,
    // sensitive-keyword filtering and CocCoc background lock start ON and
    // are applied without any confirmation; the teacher can turn each off
    // in the Rules panel. Internet lock is separate (menu Khoa) and starts
    // off. Station-reported values override this via sync below.
    const DEFAULT_LOCKED_RULE_KEYS = ["app_lock", "sensitive_keywords", "coccoc_lock"];
    let classroomRulesState = { internet_lock: false, app_lock: true, sensitive_keywords: true, coccoc_lock: true };
    let classroomRulesKnown = false; // true once applied here or reported unanimously by stations
    let classroomRulesBusy = false;
    let lastCollectResult = null;


    // Server fields for the number bubble / communication / rules.
    // Booleans may arrive as true/false, "true"/"false" or 1/0 while the
    // server side is being completed; anything unrecognised falls back.
    function boolValue(value, fallback = false) {
      if (value === true || value === 1) return true;
      if (value === false || value === 0) return false;
      if (typeof value === "string") {
        const v = value.trim().toLowerCase();
        if (["true", "1", "yes", "on"].includes(v)) return true;
        if (["false", "0", "no", "off", ""].includes(v)) return false;
      }
      return fallback;
    }
    function boolValueOrNull(value) {
      if (value === null || value === undefined) return null;
      if (typeof value === "string" && value.trim() === "") return null;
      return boolValue(value, null);
    }
    // Machine number is teacher-assigned text of digits ("7", "07", "12");
    // keep it exactly as assigned so the bubble and the card agree.
    function normalizeMachineNumber(value) {
      if (value === null || value === undefined) return "";
      const text = String(value).trim();
      return /^\d{1,6}$/.test(text) ? text : "";
    }
    function machineNumberOf(s) {
      return s ? normalizeMachineNumber(s.machine_number) : "";
    }
    // Big card number: the assigned number, else the digits already in the
    // layout label (marked unset), else a dash.
    function displayMachineNumber(s) {
      const assigned = machineNumberOf(s);
      if (assigned) return assigned;
      const fromLabel = String((s && s.id) || "").match(/(\d{1,6})\s*$/);
      return fromLabel ? fromLabel[1] : "—";
    }
    function stationNumberLabel(s) {
      const num = machineNumberOf(s);
      return num ? `Máy ${num}` : String((s && s.id) || "Máy");
    }
    function ruleValueOf(s, key) {
      if (!s) return null;
      if (s.rules && typeof s.rules === "object" && key in s.rules) return boolValueOrNull(s.rules[key]);
      if (s.classroom_rules && typeof s.classroom_rules === "object" && key in s.classroom_rules) return boolValueOrNull(s.classroom_rules[key]);
      if (key in s) return boolValueOrNull(s[key]);
      return null;
    }
    function normalizeStationRules(station) {
      const rules = {};
      CLASS_RULE_KEYS.forEach(key => { rules[key] = ruleValueOf(station, key); });
      station.rules = rules;
      CLASS_RULE_KEYS.forEach(key => { if (rules[key] !== null) station[key] = rules[key]; });
      return rules;
    }

    function ensureStationSignals(station) {
      if (!station || typeof station !== "object") return station;
      station.machine_number = normalizeMachineNumber(
        station.machine_number ?? station.machineNumber ?? station.number);
      // Default is closed: no free student messaging until the teacher
      // opens communication for that machine/room.
      station.chat_enabled = boolValue(station.chat_enabled ?? station.chatEnabled, false);
      station.bubble_enabled = boolValue(station.bubble_enabled ?? station.bubbleEnabled, false);
      station.bubble_locked = boolValue(station.bubble_locked ?? station.bubbleLocked, false);
      station.hand = !!station.hand;
      station.student_message = station.student_message && typeof station.student_message === "object"
        ? String(station.student_message.text || station.student_message.message || station.student_message.content || "")
        : String(station.student_message || "");
      station.checkin_pending = !!station.checkin_pending;
      // USB storage lock reported per station (null = not reported yet).
      station.usb_locked = boolValueOrNull(station.usb_locked ?? station.usbLocked);
      station.usb_lock_error = String(station.usb_lock_error || station.usbLockError || "");
      station.collected_dir = String(station.collected_dir || "");
      if (!("last_collect_summary" in station)) station.last_collect_summary = null;
      normalizeStationRules(station);
      return station;
    }
    stations.forEach(ensureStationSignals);

    // Icon-only signal badges (machine cards + inspector): wording lives
    // in the Vietnamese tooltip + aria-label so cards stay compact and
    // equal-height. Alert / collected counts may show a small number.
    function iconBadge(cls, iconName, label, count = "") {
      const countHtml = count !== "" && count !== null && count !== undefined && Number(count) > 0
        ? `<span class="badge-count" aria-hidden="true">${escapeHtml(count)}</span>` : "";
      return `<span class="station-badge icon-only${countHtml ? " has-count" : ""} ${cls}" title="${escapeHtml(label)}" aria-label="${escapeHtml(label)}" role="img">${icon(iconName, "ic-sm")}${countHtml}</span>`;
    }
    function stationSignalBadgeItems(s) {
      ensureStationSignals(s);
      const badges = [];
      // Thứ tự ưu tiên cho ô máy (chỉ hiện tối đa 2 biểu tượng):
      // vi phạm, giơ tay, khóa/che màn, chờ điểm danh, tin nhắn,
      // lỗi USB, đã nộp, rồi các khóa phụ.
      if (s.alert) badges.push(iconBadge("badge-alert", "alert",
        s.violationsCount ? `Cảnh báo vi phạm: ${s.violationsCount} lần` : "Máy có cảnh báo",
        s.violationsCount || ""));
      if (s.hand) badges.push(iconBadge("badge-hand", "hand", "Học sinh đang giơ tay"));
      if (s.blank) badges.push(iconBadge("badge-locked", "eye-off", "Màn hình đang che để chú ý nghe giảng"));
      else if (s.locked) badges.push(iconBadge("badge-locked", "lock", "Máy đang khóa (khóa phím và chuột)"));
      if (s.checkin_pending) badges.push(iconBadge("badge-checkin", "clipboard-check", "Chờ điểm danh"));
      if (s.student_message) badges.push(iconBadge("badge-message", "message", `Tin nhắn mới từ học sinh: ${s.student_message}`));
      if (s.usb_lock_error) badges.push(iconBadge("badge-alert", "alert", `Lỗi khóa/mở USB: ${s.usb_lock_error}`));
      if (s.submitted) badges.push(iconBadge("badge-online", "check", "Đã nộp bài"));
      if (s.status !== "offline" && s.chat_enabled) {
        badges.push(iconBadge("badge-chat-open", "message", "Giao tiếp đang mở: học sinh có thể nhắn tin cho giáo viên"));
      }
      if (!machineNumberOf(s)) badges.push(iconBadge("badge-chat-closed", "hash", "Chưa đặt số máy: bấm nút bút chì trên thẻ để đặt số máy"));
      if (s.usb_locked === true) badges.push(iconBadge("badge-rule", "plug", "Cổng USB lưu trữ đang khóa"));
      const ruleIcons = { internet_lock: "globe", app_lock: "shield", sensitive_keywords: "eye-off", coccoc_lock: "ban" };
      CLASS_RULE_KEYS.forEach(key => {
        if (ruleValueOf(s, key) === true) {
          badges.push(iconBadge("badge-rule", ruleIcons[key] || "shield",
            `Đang khóa: ${CLASS_RULE_LABELS[key]} (mở ở nhóm Khóa phần mềm & nội dung)`));
        }
      });
      return badges;
    }
    function stationSignalBadges(s) {
      return stationSignalBadgeItems(s).join("");
    }

    // Card wording: no status words on the card at all. A crossed-out
    // screen means not connected, the student screen itself means
    // connected, a blue flashing "!" means connected but no picture is
    // arriving; locked / blanked / hand / alert show as icons with
    // Vietnamese tooltips. stationStatusText only feeds those tooltips.
    function stationStatusText(s) {
      if (!s || s.status === "offline") return "";
      if (s.blank) return "Che màn";
      if (s.locked) return "Đang khóa";
      if (s.hand) return "Giơ tay";
      if (s.alert) return "Cảnh báo";
      return "";
    }
    function stationScreenHint(s) {
      if (!s || s.status === "offline") return "Máy chưa kết nối (màn hình gạch chéo)";
      if (s.blank) return "Màn hình đang che";
      if (s.locked) return "Máy đang khóa";
      if (s.hand) return "Học sinh đang giơ tay";
      if (s.alert) return "Máy có cảnh báo";
      return "Máy đang kết nối, màn hình học sinh hiện trên thẻ";
    }
    // Name shown on the compact card: the Windows user, or a dash when a
    // not-yet-connected machine has no user name to show.
    function cardUserName(s) {
      const user = stationUserName(s);
      if (user) return user;
      return s && s.status === "offline" ? "—" : "(Chưa có tên user)";
    }
    function usbStatusText(s) {
      if (!s || s.status === "offline") return "USB: máy ngoại tuyến";
      if (s.usb_lock_error) return `USB: lỗi — ${s.usb_lock_error}`;
      if (s.usb_locked === true) return "USB: đang khóa";
      if (s.usb_locked === false) return "USB: đang mở";
      return "USB: chưa rõ trạng thái";
    }

    function hasStudentSignal(s) {
      ensureStationSignals(s);
      return !!(s.hand || s.student_message);
    }

    function formatBytes(bytes) {
      const value = Number(bytes || 0);
      if (!Number.isFinite(value) || value <= 0) return "0 B";
      const units = ["B", "KB", "MB", "GB"];
      let size = value;
      let unit = 0;
      while (size >= 1024 && unit < units.length - 1) { size /= 1024; unit += 1; }
      return `${size >= 10 || unit === 0 ? Math.round(size) : size.toFixed(1)} ${units[unit]}`;
    }

    function collectSummaryInfo(station) {
      if (!station) return { files: 0, bytes: 0, dir: "", text: "", signature: "" };
      ensureStationSignals(station);
      const summary = station.last_collect_summary;
      let files = Array.isArray(station.collectedFiles) ? station.collectedFiles.length : 0;
      let bytes = 0;
      let dir = station.collected_dir || "";
      let text = "";
      if (typeof summary === "string") {
        text = summary;
        const fileMatch = summary.match(/(\d+)\s*(tệp|file|files)/i);
        if (fileMatch) files = Number(fileMatch[1]);
        const byteMatch = summary.match(/(\d+(?:[.,]\d+)?)\s*(B|KB|MB|GB)\b/i);
        if (byteMatch) {
          const mult = { B: 1, KB: 1024, MB: 1024 ** 2, GB: 1024 ** 3 }[byteMatch[2].toUpperCase()] || 1;
          bytes = Number(byteMatch[1].replace(",", ".")) * mult;
        }
        const dirMatch = summary.match(/[A-Za-z]:\\[^\s,;]+/);
        if (!dir && dirMatch) dir = dirMatch[0];
      } else if (summary && typeof summary === "object") {
        files = Number(summary.file_count ?? summary.fileCount ?? summary.files ?? summary.count ?? summary.total_files ?? summary.totalFiles ?? files) || 0;
        bytes = Number(summary.total_bytes ?? summary.totalBytes ?? summary.bytes ?? summary.size_bytes ?? summary.sizeBytes ?? summary.total_size ?? summary.totalSize ?? summary.total_size_bytes ?? summary.size ?? 0) || 0;
        dir = String(summary.collected_dir || summary.collectedDir || summary.dir || summary.path || summary.directory || dir || "");
        text = String(summary.summary || summary.message || summary.text || "");
      }
      if (!bytes && Array.isArray(station.collectedFiles)) {
        bytes = station.collectedFiles.reduce((sum, item) => {
          if (item && typeof item === "object") return sum + (Number(item.size_bytes ?? item.bytes ?? item.size ?? 0) || 0);
          return sum;
        }, 0);
      }
      return { files, bytes, dir, text, signature: JSON.stringify([summary, dir, files, bytes]) };
    }

    function showCollectResult(result) {
      lastCollectResult = result;
      const box = document.getElementById("collect-result");
      if (!box) return;
      const files = Number(result.files || 0);
      const bytes = Number(result.bytes || 0);
      const dirs = Array.isArray(result.dirs) ? result.dirs.filter(Boolean) : (result.dir ? [result.dir] : []);
      const warn = files === 0;
      box.className = `collect-result show${warn ? " warn" : ""}`;
      const demo = !liveMode || forceDemoPreview;
      box.innerHTML = `<div>
          <strong>${demo ? "[Demo] " : ""}${warn ? `${icon("alert")} Thu bài: 0 tệp` : `${icon("download")} Thu bài: ${files} tệp · ${escapeHtml(formatBytes(bytes))}`}</strong>
          ${result.machines ? `<span> · ${escapeHtml(String(result.machines))} máy đích</span>` : ""}
          ${dirs.length ? `<div>Thư mục bài đã thu: ${dirs.map(d => `<code>${escapeHtml(d)}</code>`).join(" · ")}</div>` : ""}
          ${warn ? `<div>Học sinh có thể chưa đặt file vào <code>Desktop\\NopBai</code>. Hãy nhắc học sinh đặt đúng thư mục rồi thu lại.</div>` : ""}
          ${result.exam ? `<div><strong>Chế độ kiểm tra:</strong> ${demo ? "mô phỏng thu và xóa bài trên máy mẫu; không chạm máy thật." : "bài đã lưu và kiểm chứng trên máy giáo viên thì tự xóa trên máy học sinh."}</div>` : ""}
          ${result.note ? `<div>${escapeHtml(result.note)}</div>` : ""}
        </div>
        <span style="display:inline-flex;gap:.4rem"><button class="panel-btn panel-btn-primary" onclick="openCollectedFolder()" title="Mở thư mục bài đã thu trên máy giáo viên">${icon("folder")}Mở thư mục thu</button><button class="panel-btn" onclick="document.getElementById('collect-result').className='collect-result'" title="Đóng thông báo kết quả thu bài">${icon("x", "ic-sm")}Đóng</button></span>`;
    }

    async function openCollectedFolder() {
      if (liveMode && !forceDemoPreview) {
        try {
          const res = await postApi("/api/action/open-collected");
          const dir = res.collected_dir || res.dir || res.path || (lastCollectResult && lastCollectResult.dirs && lastCollectResult.dirs[0]) || "";
          addLog("info", dir ? ` Đã mở thư mục bài đã thu: ${dir}` : " Đã mở thư mục bài đã thu trên máy giáo viên");
        } catch (err) {
          addLog("alert", `Lỗi mở thư mục bài đã thu: ${err.message}`);
        }
      } else {
        addLog("info", " [Demo] Mở thư mục bài đã thu trên máy giáo viên");
      }
    }

    function commandScopeText() {
      const online = stations.filter(s => s.status !== "offline");
      if (selectAllExplicit) return `cả phòng (${online.length} máy trực tuyến)`;
      if (selectedUids.size > 0) {
        const selectedOnline = stations.filter(s => selectedUids.has(s.uid) && s.status !== "offline").length;
        return `${selectedOnline} máy đã chọn`;
      }
      return `cả phòng (${online.length} máy trực tuyến)`;
    }

    function updateSelectionUI() {
      const online = stations.filter(s => s.status !== "offline");
      const selectedOnline = stations.filter(s => selectedUids.has(s.uid) && s.status !== "offline").length;
      const chip = document.getElementById("selection-status");
      const status = document.getElementById("selection-status-text");
      const full = selectAllExplicit
        ? `Đã chọn cả phòng — lệnh áp dụng cho ${online.length} máy trực tuyến`
        : selectedUids.size > 0
          ? `Đang chọn ${selectedOnline}/${online.length} máy trực tuyến — lệnh chỉ áp dụng cho máy đã chọn`
          : `Chưa chọn máy nào — lệnh sẽ áp dụng cho cả phòng (${online.length} máy trực tuyến)`;
      if (status) {
        status.textContent = selectedUids.size > 0 && !selectAllExplicit
          ? `Đang chọn ${selectedOnline} máy`
          : `Cả phòng · ${online.length} máy trực tuyến`;
      }
      const selBar = document.getElementById("selection-bar");
      if (selBar) {
        const showBar = selectedUids.size > 0;
        selBar.classList.toggle("hidden", !showBar);
        const barText = document.getElementById("selection-bar-text");
        if (barText && showBar) {
          barText.textContent = selectAllExplicit
            ? `Đang chọn cả phòng — ${online.length} máy trực tuyến`
            : `Đang chọn ${selectedOnline} máy`;
        }
      }
      if (chip) chip.title = full + ". Nhấp thẻ: chọn 1 máy · Kéo chuột trên lưới: khoanh chọn nhiều máy · Ctrl+A: chọn tất cả máy đang hiện · Ctrl+kéo/Ctrl+nhấp: cộng thêm · Shift+nhấp: chọn một khoảng · Bỏ chọn: áp dụng cả phòng";
      const scope = document.getElementById("message-scope");
      if (scope) scope.textContent = `Phạm vi hiện tại: ${commandScopeText()}`;
      updateCommunicationPanel();
      renderRulesPanel();
      updateUsbStatus();
      updateFilesPanel();
      const remoteBtn = document.getElementById("btn-remote-hd");
      if (remoteBtn) {
        const exactlyOneOnline = !selectAllExplicit && selectedUids.size === 1
          && stations.some(s => selectedUids.has(s.uid) && s.status !== "offline");
        remoteBtn.classList.toggle("qbtn-dimmed", !exactlyOneOnline);
        // Real disabled, not just dimmed: keyboard/AT must agree that
        // HD control needs exactly one online machine selected.
        remoteBtn.disabled = !exactlyOneOnline;
        remoteBtn.setAttribute("aria-disabled", exactlyOneOnline ? "false" : "true");
        remoteBtn.title = exactlyOneOnline
          ? "Xem và điều khiển màn hình máy đang chọn"
          : "Chọn đúng 1 máy đang trực tuyến trên lưới trước, rồi bấm Điều khiển HD";
      }
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
      // Sau guard ca thi để tiêu đề/lí do mờ của bảng khóa + nút nguồn
      // gộp đúng cả lí do chưa chọn máy lẫn lí do ca kiểm tra.
      if (typeof renderLockStatusBoard === "function") renderLockStatusBoard();
      if (typeof updatePowerButtons === "function") updatePowerButtons();
      const selectBtn = document.getElementById("btn-select-all");
      if (selectBtn) {
        setBtnLabel(selectBtn, "check", selectAllExplicit || (selectedUids.size === online.length && online.length > 0)
          ? `Bỏ chọn tất cả (${selectedUids.size})`
          : `Chọn tất cả (${selectedUids.size})`);
      }
      if (typeof syncMobileDrawerUI === "function") syncMobileDrawerUI();
    }

    function clearSelection() {
      selectedUids.clear();
      selectAllExplicit = false;
      lastClickedUid = "";
      // Inspector follows the selection: with nothing selected it must
      // not keep showing (or acting on) the previously inspected machine.
      inspectedUid = "";
      inspectedId = "";
      renderGrid();
    }

    function focusTeacherMessage(uid = "") {
      if (uid) selectOnlyStation(uid, false);
      openOverlayPanel("communication-panel");
      const input = document.getElementById("teacher-message-text");
      if (input) setTimeout(() => input.focus(), 80);
      updateSelectionUI();
    }

    function focusRulesPanel() {
      openOverlayPanel("rules-panel");
      const btn = document.querySelector('[data-rule-btn="app_lock:true"]');
      if (btn) setTimeout(() => btn.focus(), 80);
      updateSelectionUI();
    }

    function selectOnlyStation(uid, render = true) {
      const station = stations.find(s => s.uid === uid);
      if (!station) return null;
      selectedUids = new Set([uid]);
      selectAllExplicit = false;
      inspectedUid = uid;
      inspectedId = station.id;
      lastClickedUid = uid;
      if (render) renderGrid();
      else updateSelectionUI();
      return station;
    }

    async function sendTeacherMessageTo(targets, title, text, explicitTargets = false) {
      const cleanTitle = String(title || "Thông báo từ giáo viên").trim() || "Thông báo từ giáo viên";
      const cleanText = String(text || "").trim();
      if (!cleanText) throw new Error("Nội dung tin nhắn đang trống");
      if (!liveMode || forceDemoPreview) return { sent: targets.length, demo: true };
      const tq = explicitTargets
        ? `targets=${encodeURIComponent(targets.map(s => s.machineId).filter(Boolean).join(","))}`
        : targetQueryParam(targets);
      if (!tq || tq === "targets=") throw new Error("Không còn máy đích trực tuyến");
      return postApi(`/api/action/message?title=${encodeURIComponent(cleanTitle)}&text=${encodeURIComponent(cleanText)}&${tq}`);
    }

    async function sendTeacherMessage() {
      const targets = getTargetStations();
      if (!targets.length) { addLog("alert", "Không gửi tin nhắn: không có máy trực tuyến nào."); return; }
      const title = document.getElementById("teacher-message-title")?.value || "Thông báo từ giáo viên";
      const text = document.getElementById("teacher-message-text")?.value || "";
      if (!String(text).trim()) { addLog("alert", "Hãy nhập nội dung tin nhắn trước khi gửi."); focusTeacherMessage(); return; }
      try {
        const res = await sendTeacherMessageTo(targets, title, text);
        addLog("info", ` ${res.demo ? "[Demo] " : ""}Đã gửi tin nhắn tới ${res.sent ?? targets.length} máy (${commandScopeText()})`);
      } catch (err) {
        addLog("alert", `Lỗi gửi tin nhắn: ${err.message}`);
      }
    }

    function setPanelStatus(id, text, kind = "ok") {
      const el = document.getElementById(id);
      if (!el) return;
      el.textContent = text || "";
      el.className = text ? `panel-status show ${kind}` : "panel-status";
    }

    function summarizeCommunication(targets) {
      const list = Array.isArray(targets) ? targets : [];
      list.forEach(ensureStationSignals);
      return {
        total: list.length,
        bubbleOn: list.filter(s => s.bubble_enabled).length,
        bubbleLocked: list.filter(s => s.bubble_locked).length,
        chatOpen: list.filter(s => s.chat_enabled).length,
        hand: list.filter(s => s.hand).length
      };
    }

    function updateCommunicationPanel() {
      const summary = document.getElementById("communication-summary");
      const list = document.getElementById("communication-machine-status");
      if (!summary && !list) return;
      const targets = getTargetStations();
      const sum = summarizeCommunication(targets);
      if (summary) {
        summary.innerHTML = [
(!liveMode || forceDemoPreview ? `<span class="station-badge badge-hand">Demo · dữ liệu giả</span>` : ""),
`<span class="station-badge badge-selected">${escapeHtml(commandScopeText())}</span>`,
`<span class="station-badge ${sum.bubbleOn ? "badge-bubble-on" : "badge-bubble-off"}">${icon("bubble", "ic-sm")}Bong bóng bật ${sum.bubbleOn}/${sum.total}${sum.bubbleLocked ? ` · khóa ${sum.bubbleLocked}` : ""}</span>`,
`<span class="station-badge ${sum.chatOpen ? "badge-chat-open" : "badge-chat-closed"}">${icon("message", "ic-sm")}Giao tiếp mở ${sum.chatOpen}/${sum.total}</span>`,
`<span class="station-badge badge-hand">${icon("hand", "ic-sm")}Giơ tay ${sum.hand}</span>`
        ].join("");
      }
      if (list) {
        list.innerHTML = targets.length ? targets.map(s => {
          ensureStationSignals(s);
          const cls = s.hand ? "machine-status-chip hand" : (s.chat_enabled ? "machine-status-chip chat-open" : "machine-status-chip");
          return `<span class="${cls}" title="${escapeHtml(stationDisplayName(s))}">${escapeHtml(stationNumberLabel(s))} · ${escapeHtml(stationDisplayName(s))} · giao tiếp ${s.chat_enabled ? "mở" : "đóng"} · bong bóng ${s.bubble_enabled ? "bật" : "tắt"}${s.bubble_locked ? " (khóa)" : ""}${s.hand ? " · giơ tay" : ""}</span>`;
        }).join("") : `<span class="machine-status-chip">Chưa có máy trực tuyến</span>`;
      }
    }

    // One bubble call carries the full desired state for the scope.
    // Base values preserve the safer side when machines differ: a lock
    // that exists somewhere is kept, chat only stays open when it is open
    // everywhere (default closed). Applying therefore synchronises the
    // scope to one bubble/chat state, as the panel note says.
    function desiredBubbleState(targets, patch) {
      const list = Array.isArray(targets) ? targets : [];
      list.forEach(ensureStationSignals);
      const state = {
        enabled: list.some(s => s.bubble_enabled),
        locked: list.some(s => s.bubble_locked),
        chat_enabled: list.length > 0 && list.every(s => s.chat_enabled),
        ...patch
      };
      if (state.locked) state.enabled = true;
      if (state.chat_enabled) state.enabled = true;
      if (!state.enabled) { state.locked = false; state.chat_enabled = false; }
      return state;
    }

    function applyBubbleStateLocal(targets, state) {
      targets.forEach(s => {
        ensureStationSignals(s);
        s.bubble_enabled = !!state.enabled;
        s.bubble_locked = !!state.locked;
        s.chat_enabled = !!state.chat_enabled;
      });
    }

    async function sendBubbleState(patch, actionLabel) {
      const targets = getTargetStations();
      if (!targets.length) {
        const msg = `Không ${actionLabel}: không có máy trực tuyến nào trong phạm vi hiện tại.`;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
      const state = desiredBubbleState(targets, patch);
      const scope = commandScopeText();
      try {
        let sent = targets.length;
        if (liveMode && !forceDemoPreview) {
          const tq = targetQueryParam(targets);
          if (!tq) throw new Error("Không còn máy đích trực tuyến");
          const numberPart = targets.length === 1 && machineNumberOf(targets[0])
            ? `&machine_number=${encodeURIComponent(machineNumberOf(targets[0]))}` : "";
          const res = await postApi(
`/api/action/bubble?enabled=${state.enabled}&locked=${state.locked}${numberPart}&chat_enabled=${state.chat_enabled}&${tq}`);
          sent = res.sent ?? targets.length;
        }
        applyBubbleStateLocal(targets, state);
        const detail = `bong bóng ${state.enabled ? "bật" : "tắt"}${state.enabled && state.locked ? " (đã khóa)" : ""}, giao tiếp ${state.chat_enabled ? "mở" : "đóng"}`;
        const msg = `${liveMode && !forceDemoPreview ? "" : "[Demo] "}Đã ${actionLabel} trên ${sent} máy (${scope}): ${detail}.`;
        setPanelStatus("communication-status", msg, "ok");
        addLog("info", ` ${msg}`);
        renderGrid();
        return true;
      } catch (err) {
        const msg = `Lỗi ${actionLabel} (${scope}): ${err.message}. Trạng thái bong bóng/giao tiếp cũ được giữ nguyên.`;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
    }

    function setBubbleEnabled(enabled) {
      return sendBubbleState({ enabled: !!enabled }, enabled ? "bật bong bóng" : "tắt bong bóng (đóng luôn giao tiếp)");
    }
    function setBubbleLocked(locked) {
      return sendBubbleState(
        locked ? { enabled: true, locked: true } : { locked: false },
        locked ? "khóa bong bóng" : "mở khóa bong bóng");
    }
    function setChatEnabled(enabled) {
      return sendBubbleState(
        enabled ? { enabled: true, chat_enabled: true } : { chat_enabled: false },
        enabled ? "mở giao tiếp" : "đóng giao tiếp");
    }

    async function clearHandForTargets(targets, explicitTargets = false) {
      const list = (Array.isArray(targets) ? targets : []).filter(Boolean);
      if (!list.length) {
        const msg = "Không hạ tay được: không có máy trực tuyến nào trong phạm vi hiện tại.";
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
      const scope = explicitTargets
        ? list.map(s => stationNumberLabel(s)).join(", ")
        : commandScopeText();
      try {
        let sent = list.length;
        if (liveMode && !forceDemoPreview) {
          const tq = explicitTargets
            ? `targets=${encodeURIComponent(list.map(s => s.machineId).filter(Boolean).join(","))}`
            : targetQueryParam(list);
          if (!tq || tq === "targets=") throw new Error("Không còn máy đích trực tuyến");
          const res = await postApi(`/api/action/hand-clear?${tq}`);
          sent = res.sent ?? list.length;
        }
        list.forEach(s => {
          ensureStationSignals(s);
          s.hand = false;
          s.student_message = "";
          if (s.status === "hand") s.status = "online";
        });
        const msg = `${liveMode && !forceDemoPreview ? "" : "[Demo] "}Đã hạ tay / đánh dấu đã xử lý cho ${sent} máy (${scope}).`;
        setPanelStatus("communication-status", msg, "ok");
        addLog("info", ` ${msg}`);
        renderGrid();
        return true;
      } catch (err) {
        const msg = `Lỗi hạ tay / đã xử lý (${scope}): ${err.message}`;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
    }

    function clearHandScope() {
      return clearHandForTargets(getTargetStations(), false);
    }

    async function handleStudentSignal(uid) {
      const station = stations.find(s => s.uid === uid);
      if (!station) return false;
      if (station.status === "offline") {
        addLog("alert", `Không hạ tay được cho ${stationNumberLabel(station)}: máy đang ngoại tuyến.`);
        return false;
      }
      return clearHandForTargets([station], true);
    }

    function replyToStudent(uid) {
      const station = selectOnlyStation(uid, true);
      if (!station) return;
      ensureStationSignals(station);
      const title = document.getElementById("teacher-message-title");
      if (title) {
        title.value = station.chat_enabled
          ? `Trả lời ${stationNumberLabel(station)}`
          : `Thông báo tới ${stationNumberLabel(station)}`;
      }
      if (!station.chat_enabled) {
        addLog("info", `${stationNumberLabel(station)} đang đóng giao tiếp: tin thầy gửi là thông báo một chiều, học sinh chưa nhắn lại được. Bấm “Mở giao tiếp” nếu muốn học sinh trả lời.`);
      }
      focusTeacherMessage(uid);
    }

    async function saveMachineNumber(uid, rawValue) {
      const station = stations.find(s => s.uid === uid);
      if (!station) return false;
      let raw = rawValue;
      if (raw === undefined || raw === null) {
        const input = document.querySelector(`[data-field="machine-number"][data-uid="${CSS.escape(uid)}"]`);
        raw = input ? input.value : (machineNumberDrafts[uid] ?? "");
      }
      const number = String(raw ?? "").trim();
      if (!/^\d{1,6}$/.test(number) || Number(number) < 1) {
        const msg = `Số máy chưa hợp lệ cho ${station.id}: thầy nhập số nguyên từ 1 đến 999999 (ví dụ 7 hoặc 07) rồi bấm Lưu.`;
        machineNumberDrafts[uid] = number;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
      const duplicate = stations.find(s => s.uid !== uid
        && machineNumberOf(s) && Number(machineNumberOf(s)) === Number(number));
      if (duplicate) {
        const msg = `Số máy ${number} đã được đặt cho ${stationNumberLabel(duplicate)} (${stationDisplayName(duplicate)}). Thầy chọn số khác để bong bóng không trùng nhau.`;
        machineNumberDrafts[uid] = number;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
      try {
        if (liveMode && !forceDemoPreview) {
          if (!station.machineId) throw new Error("Máy chưa có mã máy trạm để lưu số máy phía server");
          await postApi(`/api/action/machine-number?number=${encodeURIComponent(number)}&targets=${encodeURIComponent(station.machineId)}`);
        }
        station.machine_number = number;
        delete machineNumberDrafts[uid];
        editingNumberUid = "";
        if (liveMode && !forceDemoPreview) saveLiveMeta(false);
        else saveLayoutToStorage(false);
        const msg = `${liveMode && !forceDemoPreview ? "" : "[Demo] "}Đã lưu số máy ${number} cho ${stationDisplayName(station)}; các lần khởi động sau tự hiện lại, chỉ đổi khi thầy nhập lại.`;
        setPanelStatus("communication-status", msg, "ok");
        addLog("info", ` ${msg}`);
        renderGrid();
        return true;
      } catch (err) {
        machineNumberDrafts[uid] = number;
        const msg = `Lỗi lưu số máy ${number} cho ${stationDisplayName(station)}: ${err.message}. Số cũ vẫn giữ nguyên, thầy kiểm tra server rồi bấm Lưu lại.`;
        setPanelStatus("communication-status", msg, "error");
        addLog("alert", msg);
        renderGrid();
        return false;
      }
    }

    // ---- Classroom rules (Khóa Internet / ứng dụng / từ khóa / Cốc Cốc) ----
    function syncClassroomRulesFromStations() {
      const online = stations.filter(s => s.status !== "offline");
      CLASS_RULE_KEYS.forEach(key => {
        const reported = online.map(s => ruleValueOf(s, key)).filter(v => v !== null);
        if (reported.length && reported.every(v => v === reported[0])) {
          classroomRulesState[key] = reported[0];
          classroomRulesKnown = true;
        }
      });
    }

    function renderRulesPanel() {
      const scopeEl = document.getElementById("rules-scope");
      if (!scopeEl && !document.getElementById("lock-status-board")) return;
      syncClassroomRulesFromStations();
      const targets = getTargetStations();
      if (scopeEl) scopeEl.textContent = `${!liveMode || forceDemoPreview ? "Demo · dữ liệu giả · " : ""}Phạm vi hiện tại: ${commandScopeText()}`;
      CLASS_RULE_KEYS.forEach(key => {
        const statusEl = document.getElementById(`rule-status-${key}`);
        const reported = targets.map(s => ruleValueOf(s, key)).filter(v => v !== null);
        const onCount = reported.filter(Boolean).length;
        let text, cls, effectiveOn, effectiveOff;
        const isDefaultLocked = DEFAULT_LOCKED_RULE_KEYS.includes(key);
        if (!targets.length) {
          text = classroomRulesState[key]
            ? `Đang khóa${isDefaultLocked ? " (mặc định)" : ""} · chưa có máy kết nối`
            : "Đang mở · chưa có máy kết nối";
          cls = classroomRulesState[key] ? "rule-status on" : "rule-status off";
          effectiveOn = classroomRulesState[key]; effectiveOff = !effectiveOn;
        } else if (reported.length === targets.length) {
          if (onCount === targets.length) { text = `Đang khóa${isDefaultLocked ? " (mặc định)" : ""} · ${onCount}/${targets.length} máy`; cls = "rule-status on"; }
          else if (onCount === 0) { text = `Đang mở${isDefaultLocked ? " (mặc định là khóa)" : ""} · 0/${targets.length} máy`; cls = "rule-status off"; }
          else { text = `Đang khóa ở ${onCount}/${targets.length} máy`; cls = "rule-status mixed"; }
          effectiveOn = onCount === targets.length;
          effectiveOff = onCount === 0;
        } else if (reported.length > 0) {
          text = onCount === 0
            ? `Đang mở · 0/${reported.length} máy đã báo`
            : `Đang khóa ở ${onCount}/${reported.length} máy đã báo`;
          cls = onCount === 0 ? "rule-status off" : (onCount === reported.length ? "rule-status on" : "rule-status mixed");
          effectiveOn = onCount === reported.length;
          effectiveOff = onCount === 0;
        } else {
          effectiveOn = !!classroomRulesState[key];
          effectiveOff = !effectiveOn;
          text = effectiveOn
            ? `Đang khóa${isDefaultLocked ? " (mặc định)" : ""} · ${targets.length} máy trong phạm vi`
            : `Đang mở · ${targets.length} máy trong phạm vi`;
          cls = effectiveOn ? "rule-status on" : "rule-status off";
        }
        if (statusEl) { statusEl.textContent = text; statusEl.className = cls; }
        const menuStatusEl = document.getElementById(`rules-menu-status-${key}`);
        if (menuStatusEl) { menuStatusEl.textContent = text; menuStatusEl.className = cls; }
        document.querySelectorAll(`[data-rule-btn^="${CSS.escape(key)}:"]`).forEach(btn => {
          const wantOn = btn.dataset.ruleBtn === `${key}:true`;
          const active = wantOn ? effectiveOn : effectiveOff;
          btn.className = active ? (wantOn ? "active-on" : "active-off") : "";
          btn.setAttribute("aria-pressed", active ? "true" : "false");
          btn.disabled = classroomRulesBusy;
        });
      });
      // Số máy khóa Internet/USB/phần mềm-nội dung hiện một chỗ duy
      // nhất ở bảng trạng thái khóa đầu menu; ở đây chỉ giữ trạng thái
      // bấm của hai nút Internet.
      {
        const reported = targets.map(st => ruleValueOf(st, "internet_lock")).filter(v => v !== null);
        const onCount = reported.filter(Boolean).length;
        const lockBtn = document.getElementById("btn-internet-lock");
        const unlockBtn = document.getElementById("btn-internet-unlock");
        if (lockBtn) { lockBtn.disabled = classroomRulesBusy; lockBtn.setAttribute("aria-pressed", reported.length && onCount === reported.length ? "true" : "false"); }
        if (unlockBtn) { unlockBtn.disabled = classroomRulesBusy; unlockBtn.setAttribute("aria-pressed", reported.length && onCount === 0 ? "true" : "false"); }
      }
      if (typeof renderLockStatusBoard === "function") renderLockStatusBoard();
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
    }

    async function setClassroomRule(key, enabled) {
      if (!CLASS_RULE_KEYS.includes(key) || classroomRulesBusy) return false;
      const targets = getTargetStations();
      const label = CLASS_RULE_LABELS[key];
      if (!targets.length) {
        const msg = `Không áp dụng được “${label}”: không có máy trực tuyến nào trong phạm vi hiện tại.`;
        setPanelStatus("rules-status", msg, "error");
        addLog("alert", msg);
        return false;
      }
      const scope = commandScopeText();
      classroomRulesBusy = true;
      renderRulesPanel();
      try {
        let sent = targets.length;
        if (liveMode && !forceDemoPreview) {
          const tq = targetQueryParam(targets);
          if (!tq) throw new Error("Không còn máy đích trực tuyến");
          // Cập nhật từng phần đúng một mục: máy chủ trộn với trạng
          // thái hiện tại của từng máy. Gửi kèm cả bốn mục theo trạng
          // thái chung cũ có thể mở/khóa oan SafeGuard ở máy đang
          // lệch trạng thái với phần còn lại của phòng.
          const res = await postApi(
            `/api/action/rules?${key}=${!!enabled}&${tq}`);
          sent = res.sent ?? targets.length;
          // Máy thuộc ca bị máy chủ bỏ qua: không đánh dấu quy tắc mới
          // lên chúng ở giao diện, trạng thái thật của chúng giữ nguyên.
          const skippedIds = new Set(Array.isArray(res.skipped_machine_ids)
            ? res.skipped_machine_ids : []);
          if (skippedIds.size) {
            targets.splice(0, targets.length,
              ...targets.filter(s => !skippedIds.has(s.machineId)));
          }
        }
        classroomRulesState = { ...classroomRulesState, [key]: !!enabled };
        classroomRulesKnown = true;
        targets.forEach(s => {
          ensureStationSignals(s);
          s.rules = { ...s.rules, [key]: !!enabled };
          s[key] = !!enabled;
        });
        const msg = `${liveMode && !forceDemoPreview ? "" : "[Demo] "}Đã ${enabled ? "khóa lại" : "mở khóa"} “${label}” cho ${sent} máy (${scope}); các mục khóa còn lại của từng máy giữ nguyên.`;
        setPanelStatus("rules-status", msg, "ok");
        addLog(enabled ? "alert" : "info", ` ${msg}`);
        renderGrid();
        return true;
      } catch (err) {
        const msg = `Không áp dụng được “${label}” (${scope}): ${err.message}. ` +
`Trạng thái khóa/mở cũ được giữ nguyên, thầy thử lại sau ít phút.`;
        setPanelStatus("rules-status", msg, "error");
        addLog("alert", msg);
        return false;
      } finally {
        classroomRulesBusy = false;
        renderRulesPanel();
      }
    }

    // ---- Bảng trạng thái khóa: khóa tạm thời vs khóa mặc định ----
    // Phân biệt đúng trạng thái hiện có trong code, không tự bịa:
    // - Khóa TẠM THỜI do giáo viên đặt trong tiết (mặc định mở):
    //   khóa màn hình/che màn (s.locked/s.blank), Khóa Internet
    //   (internet_lock, mặc định false), Khóa USB (usb_locked, mặc
    //   định mở). Đây là phần duy nhất nút "Mở khóa tạm thời" mở.
    // - Khóa MẶC ĐỊNH an toàn luôn khóa (DEFAULT_LOCKED_RULE_KEYS):
    //   SafeGuard app_lock, sensitive_keywords, coccoc_lock. Nút mở
    //   khóa tạm thời KHÔNG BAO GIỜ mở các mục này; nếu giáo viên đã
    //   mở tạm thời một mục mặc định (giá trị false) thì bảng báo rõ
    //   và lúc rời phòng/chuyển phòng mới hỏi khóa lại.
    // Máy chưa báo một trạng thái (null) được đếm "chưa rõ", không
    // coi là đang mở. Chỉ máy trực tuyến mới đếm/mở được; máy ngoại
    // tuyến giữ nguyên trạng thái phía học sinh, máy chủ đã nhớ trạng
    // thái khóa của chúng cho lần kết nối lại.
    let lockBoardBusy = false;

    function lockScopeStations() {
      const online = stations.filter(s => s.status !== "offline");
      if (selectedUids.size > 0 && !selectAllExplicit) {
        return online.filter(s => selectedUids.has(s.uid));
      }
      return online;
    }

    function summarizeLocks(list) {
      const targets = (Array.isArray(list) ? list : [])
        .filter(s => s && s.status !== "offline");
      targets.forEach(ensureStationSignals);
      const defaults = {};
      DEFAULT_LOCKED_RULE_KEYS.forEach(key => {
        const reported = targets.map(s => ruleValueOf(s, key))
          .filter(v => v !== null);
        defaults[key] = {
          on: reported.filter(Boolean).length,
          reported: reported.length,
          opened: reported.filter(v => v === false).length,
        };
      });
      const internetReported = targets
        .map(s => ruleValueOf(s, "internet_lock")).filter(v => v !== null);
      const usbReported = targets.filter(s => s.usb_locked !== null
        && s.usb_locked !== undefined);
      const hasTemporary = s => !!(s.locked || s.blank
        || ruleValueOf(s, "internet_lock") === true
        || s.usb_locked === true);
      const hasDefaultOpened = s => DEFAULT_LOCKED_RULE_KEYS
        .some(key => ruleValueOf(s, key) === false);
      const summary = {
        total: targets.length,
        screen: targets.filter(s => s.locked || s.blank).length,
        internetOn: internetReported.filter(Boolean).length,
        internetReported: internetReported.length,
        usbOn: usbReported.filter(s => s.usb_locked === true).length,
        usbReported: usbReported.length,
        usbErrors: targets.filter(s => s.usb_lock_error).length,
        defaults,
        temporaryMachines: targets.filter(hasTemporary).length,
        defaultOpenedMachines: targets.filter(hasDefaultOpened).length,
      };
      summary.hasTemporary = summary.temporaryMachines > 0;
      summary.hasDefaultOpened = summary.defaultOpenedMachines > 0;
      summary.hasDeviation = summary.hasTemporary || summary.hasDefaultOpened;
      return summary;
    }

    function lockDeviationText(summary) {
      const parts = [];
      if (summary.screen) parts.push(`khóa màn hình ${summary.screen} máy`);
      if (summary.internetOn) parts.push(`khóa Internet ${summary.internetOn} máy`);
      if (summary.usbOn) parts.push(`khóa USB ${summary.usbOn} máy`);
      const opened = DEFAULT_LOCKED_RULE_KEYS
        .filter(key => summary.defaults[key].opened > 0)
        .map(key => `${CLASS_RULE_SHORT_LABELS[key]} đang mở ở ${summary.defaults[key].opened} máy`);
      return { temporary: parts.join(", "), opened: opened.join(", ") };
    }

    function renderLockStatusBoard() {
      const board = document.getElementById("lock-status-board");
      if (!board) return;
      const explicit = selectedUids.size > 0 && !selectAllExplicit;
      const targets = lockScopeStations();
      const summary = summarizeLocks(targets);
      const roomSummary = explicit
        ? summarizeLocks(stations.filter(s => s.status !== "offline"))
        : summary;
      const setText = (id, text) => {
        const el = document.getElementById(id);
        if (el) el.textContent = text;
      };
      setText("lock-board-scope", explicit
        ? `Máy đã chọn · ${summary.total} máy trực tuyến`
        : `Cả phòng · ${summary.total} máy trực tuyến`);
      setText("lock-board-screen", `${summary.screen}/${summary.total} máy`);
      setText("lock-board-internet", summary.internetReported < summary.total
        ? `${summary.internetOn}/${summary.internetReported} máy đã báo · chưa rõ ${summary.total - summary.internetReported}`
        : `${summary.internetOn}/${summary.total} máy`);
      setText("lock-board-usb", (summary.usbReported < summary.total
        ? `${summary.usbOn}/${summary.usbReported} máy đã báo · chưa rõ ${summary.total - summary.usbReported}`
        : `${summary.usbOn}/${summary.total} máy`)
        + (summary.usbErrors ? ` · lỗi ${summary.usbErrors} máy` : ""));
      setText("lock-board-software", summary.total
        ? DEFAULT_LOCKED_RULE_KEYS.map(key => {
            const d = summary.defaults[key];
            return `${CLASS_RULE_SHORT_LABELS[key]} ${d.on}/${d.reported}`;
          }).join(" · ")
        : "Chưa có máy trực tuyến");
      const note = document.getElementById("lock-board-note");
      if (note) {
        const deviation = lockDeviationText(summary);
        let text;
        if (!summary.total) {
          text = "Chưa có máy trực tuyến trong phạm vi hiện tại nên chưa đếm/mở khóa được. Máy ngoại tuyến giữ nguyên trạng thái khóa phía học sinh.";
        } else if (summary.hasDefaultOpened) {
          text = `Khóa mặc định an toàn đang mở tạm thời: ${deviation.opened}. `
            + "Nút Mở khóa tạm thời không mở thêm các mục này; muốn khóa lại thì vào “Khóa / mở từng mục…”. "
            + (summary.hasTemporary
              ? `Ngoài ra còn khóa tạm thời: ${deviation.temporary}.`
              : "Không còn khóa tạm thời màn hình/Internet/USB.");
        } else if (summary.hasTemporary) {
          text = `Còn ${summary.temporaryMachines} máy có khóa tạm thời (${deviation.temporary}). `
            + "Mở khóa tạm thời chỉ mở màn hình/Internet/USB, giữ nguyên SafeGuard và khóa mặc định."
            + (explicit && roomSummary.temporaryMachines > summary.temporaryMachines
              ? ` Cả phòng còn ${roomSummary.temporaryMachines} máy có khóa tạm thời.`
              : "");
        } else {
          text = "Không còn khóa tạm thời màn hình/Internet/USB trong phạm vi này. SafeGuard và khóa mặc định vẫn giữ nguyên.";
        }
        note.textContent = text;
        note.className = `lock-board-note${summary.hasDefaultOpened ? " warn" : ""}`;
      }
      const btn = document.getElementById("btn-unlock-temporary");
      if (!btn) return;
      const examScope = typeof examGuardScope === "function"
        ? examGuardScope() : { mode: "none" };
      let reason = "";
      if (lockBoardBusy) reason = "Đang gửi lệnh mở khóa tạm thời, thầy chờ ít giây…";
      else if (classroomRulesBusy || usbBusy) reason = "Đang gửi một lệnh khóa/mở khác, thầy chờ lệnh đó xong rồi bấm lại.";
      else if (!summary.total) reason = "Chưa có máy trực tuyến trong phạm vi hiện tại nên chưa mở khóa tạm thời được.";
      else if (!summary.hasTemporary) reason = "Không còn khóa tạm thời màn hình/Internet/USB trong phạm vi này nên nút này tạm mờ. SafeGuard và khóa mặc định không bị nút này mở.";
      else if (examScope.mode === "blocked") reason = `Ca kiểm tra: ${examScope.reason} Mở khóa tạm thời tạm khóa với máy đã chọn thuộc ca.`;
      btn.disabled = !!reason;
      btn.setAttribute("aria-disabled", reason ? "true" : "false");
      if (reason) delete btn.dataset.examGuardDisabled;
      const label = document.getElementById("btn-unlock-temporary-label");
      if (label) {
        label.textContent = lockBoardBusy
          ? "Đang mở khóa tạm thời…"
          : summary.hasTemporary
            ? `Mở khóa tạm thời (${summary.temporaryMachines} máy${explicit ? " đã chọn" : " cả phòng"})`
            : "Mở khóa tạm thời";
      }
      btn.title = reason || ("Mở khóa màn hình, Internet và USB do giáo viên đặt trong tiết cho "
        + (explicit ? `${summary.temporaryMachines} máy đã chọn đang còn khóa tạm thời` : "cả phòng")
        + ". Không mở SafeGuard, chặn nội dung 18+/bạo lực hay Cốc Cốc chạy nền (khóa mặc định an toàn)."
        + (examScope.mode === "caution"
          ? ` Ca kiểm tra: đang có ca ${examScope.label}; lệnh cả phòng sẽ tự bỏ qua máy thuộc ca, máy còn lại vẫn nhận lệnh.`
          : ""));
    }

    // Mở CHỈ khóa tạm thời (màn hình/Internet/USB). Internet đi qua
    // cập nhật từng phần internet_lock=false: máy chủ trộn với trạng
    // thái hiện tại của từng máy nên app_lock/sensitive/coccoc giữ
    // đúng nguyên trạng từng máy, kể cả khi các máy đang lệch nhau.
    // restoreDefaults=true (chỉ dùng lúc rời phòng/thoát khi thầy chọn
    // chuẩn hóa) mới khóa lại ba mục mặc định đang mở tạm thời.
    async function unlockTemporaryLocks(options = {}) {
      const wholeRoom = !!options.wholeRoom;
      const restoreDefaults = !!options.restoreDefaults;
      if (lockBoardBusy) {
        return { ok: false, errors: ["Đang gửi lệnh mở khóa tạm thời khác."], skipped: [] };
      }
      const explicit = !wholeRoom && selectedUids.size > 0 && !selectAllExplicit;
      const targets = wholeRoom
        ? stations.filter(s => s.status !== "offline")
        : lockScopeStations();
      targets.forEach(ensureStationSignals);
      const screenTargets = targets.filter(s => s.locked || s.blank);
      const internetTargets = targets
        .filter(s => ruleValueOf(s, "internet_lock") === true);
      const usbTargets = targets.filter(s => s.usb_locked === true);
      const defaultOpenedTargets = restoreDefaults
        ? targets.filter(s => DEFAULT_LOCKED_RULE_KEYS
            .some(key => ruleValueOf(s, key) === false))
        : [];
      const scopeLabel = explicit
        ? `${targets.length} máy đã chọn` : `cả phòng (${targets.length} máy trực tuyến)`;
      if (!screenTargets.length && !internetTargets.length
          && !usbTargets.length && !defaultOpenedTargets.length) {
        if (!options.quiet) {
          addLog("info", ` Không còn khóa tạm thời nào để mở trong phạm vi ${scopeLabel}; SafeGuard và khóa mặc định giữ nguyên.`);
        }
        renderLockStatusBoard();
        return { ok: true, nothing: true, errors: [], skipped: [] };
      }
      lockBoardBusy = true;
      renderLockStatusBoard();
      const errors = [];
      const skipped = new Set();
      const done = [];
      const tqFor = list => {
        if (!explicit) return "targets=all";
        const ids = list.map(s => s.machineId).filter(Boolean);
        return ids.length ? `targets=${encodeURIComponent(ids.join(","))}` : null;
      };
      const noteSkipped = res => {
        (Array.isArray(res && res.skipped_machine_ids)
          ? res.skipped_machine_ids : []).forEach(id => skipped.add(id));
        if (res && Number(res.skipped_exam || 0) > 0 && res.message) {
          addLog("alert", ` ${res.message}`);
        }
      };
      try {
        if (!liveMode || forceDemoPreview) {
          screenTargets.forEach(s => { s.locked = false; s.blank = false; s.mode = "normal"; });
          internetTargets.forEach(s => {
            ensureStationSignals(s);
            s.rules = { ...s.rules, internet_lock: false };
            s.internet_lock = false;
          });
          usbTargets.forEach(s => { s.usb_locked = false; s.usb_lock_error = ""; });
          defaultOpenedTargets.forEach(s => {
            ensureStationSignals(s);
            const next = { ...s.rules };
            DEFAULT_LOCKED_RULE_KEYS.forEach(key => { next[key] = true; s[key] = true; });
            s.rules = next;
          });
          if (screenTargets.length) done.push(`màn hình ${screenTargets.length} máy`);
          if (internetTargets.length) done.push(`Internet ${internetTargets.length} máy`);
          if (usbTargets.length) done.push(`USB ${usbTargets.length} máy`);
          if (defaultOpenedTargets.length) done.push(`khóa lại mặc định ${defaultOpenedTargets.length} máy`);
        } else {
          if (screenTargets.length) {
            try {
              const tq = tqFor(screenTargets);
              if (!tq) throw new Error("danh sách máy đích trống");
              const res = await postApi(`/api/action/unlock?${tq}`);
              noteSkipped(res);
              screenTargets.forEach(s => {
                if (!skipped.has(s.machineId)) { s.locked = false; s.blank = false; }
              });
              done.push(`màn hình ${res.sent ?? screenTargets.length} máy`);
            } catch (err) { errors.push(`mở khóa màn hình: ${err.message}`); }
          }
          if (internetTargets.length) {
            try {
              const tq = tqFor(internetTargets);
              if (!tq) throw new Error("danh sách máy đích trống");
              // Chỉ internet_lock=false: không gửi kèm app_lock/
              // sensitive/coccoc nên khóa mặc định từng máy giữ nguyên.
              const res = await postApi(`/api/action/rules?internet_lock=false&${tq}`);
              noteSkipped(res);
              internetTargets.forEach(s => {
                if (skipped.has(s.machineId)) return;
                ensureStationSignals(s);
                s.rules = { ...s.rules, internet_lock: false };
                s.internet_lock = false;
              });
              done.push(`Internet ${res.sent ?? internetTargets.length} máy`);
            } catch (err) { errors.push(`mở Internet: ${err.message}`); }
          }
          if (usbTargets.length) {
            try {
              const tq = tqFor(usbTargets);
              if (!tq) throw new Error("danh sách máy đích trống");
              const res = await postApi(`/api/action/usb-lock?locked=false&${tq}`);
              noteSkipped(res);
              // Trạng thái USB thật do máy học sinh báo về ở lần quét
              // sau; không tự đánh dấu đã mở trước khi máy báo.
              done.push(`USB ${res.sent ?? usbTargets.length} máy (chờ máy báo lại)`);
            } catch (err) { errors.push(`mở USB: ${err.message}`); }
          }
          if (defaultOpenedTargets.length) {
            try {
              const tq = tqFor(defaultOpenedTargets);
              if (!tq) throw new Error("danh sách máy đích trống");
              const res = await postApi(
                `/api/action/rules?app_lock=true&sensitive_keywords=true&coccoc_lock=true&${tq}`);
              noteSkipped(res);
              defaultOpenedTargets.forEach(s => {
                if (skipped.has(s.machineId)) return;
                ensureStationSignals(s);
                const next = { ...s.rules };
                DEFAULT_LOCKED_RULE_KEYS.forEach(key => { next[key] = true; s[key] = true; });
                s.rules = next;
              });
              done.push(`khóa lại mặc định ${res.sent ?? defaultOpenedTargets.length} máy`);
            } catch (err) { errors.push(`khóa lại mặc định: ${err.message}`); }
          }
        }
      } finally {
        lockBoardBusy = false;
      }
      const ok = !errors.length && !skipped.size;
      if (!options.quiet || !ok) {
        if (done.length) {
          addLog(ok ? "info" : "alert",
            ` ${liveMode && !forceDemoPreview ? "" : "[Demo] "}Đã mở khóa tạm thời (${scopeLabel}): ${done.join(", ")}. SafeGuard và khóa mặc định ${restoreDefaults ? "đã khóa lại nếu đang mở tạm thời" : "giữ nguyên"}.`);
        }
        if (skipped.size) {
          addLog("alert", ` Chưa mở được khóa tạm thời ở máy thuộc ca kiểm tra: ${[...skipped].join(", ")}. Các máy đó giữ nguyên trạng thái ca đang giữ.`);
        }
        errors.forEach(message => addLog("alert", ` Lỗi ${message} (${scopeLabel}).`));
      }
      renderGrid();
      return { ok, errors, skipped: [...skipped], done };
    }

    // Nhắc trước khi rời phòng hiện tại (chuyển/xóa/sửa phòng đang
    // dùng) nếu còn khóa tạm thời hoặc khóa mặc định đang mở tạm
    // thời. Không chặn cứng: thầy chọn mở/chuẩn hóa rồi rời, giữ
    // nguyên mà rời, hoặc ở lại. Trả "none" khi không có gì để nhắc
    // (nơi gọi tự hỏi xác nhận như cũ), "unlock" | "keep" | "stay".
    async function confirmLeaveRoomWithLocks({
      title, verb, stayText = "Ở lại phòng này", extraMessage = "",
    }) {
      const summary = summarizeLocks(
        stations.filter(s => s.status !== "offline"));
      if (!summary.hasDeviation) return "none";
      const deviation = lockDeviationText(summary);
      const lines = [];
      if (summary.hasTemporary) {
        lines.push(`Phòng hiện tại còn khóa tạm thời do thầy đặt trong tiết: ${deviation.temporary} (tổng ${summary.temporaryMachines} máy).`);
      }
      if (summary.hasDefaultOpened) {
        lines.push(`Khóa mặc định an toàn đang mở tạm thời: ${deviation.opened}.`);
      }
      if (extraMessage) lines.push(extraMessage);
      lines.push("Thầy chọn mở khóa tạm thời"
        + (summary.hasDefaultOpened ? " và khóa lại mặc định" : "")
        + ` rồi ${verb}, giữ nguyên trạng thái khóa mà ${verb}, hoặc ở lại để xử lí trước. SafeGuard và khóa mặc định không tự bị mở.`);
      const choice = await showConfirmModal({
        title,
        message: lines.join("\n\n"),
        extraText: summary.hasTemporary && summary.hasDefaultOpened
          ? `Mở tạm thời + khóa lại mặc định rồi ${verb}`
          : summary.hasTemporary
            ? `Mở khóa tạm thời rồi ${verb}`
            : `Khóa lại mặc định rồi ${verb}`,
        confirmText: `Giữ nguyên và ${verb}`,
        cancelText: stayText,
        danger: true,
      });
      if (choice === true) return "keep";
      if (choice !== "extra") return "stay";
      const result = await unlockTemporaryLocks({
        wholeRoom: true, restoreDefaults: true,
      });
      if (!result.ok) {
        await showNoticeModal({
          title: "Chưa rời phòng được theo lựa chọn mở khóa",
          message: "Chưa mở/chuẩn hóa hết khóa nên em chưa "
            + `${verb} để tránh máy còn khóa mà thầy không biết.\n\n`
            + [...result.errors,
               result.skipped.length
                 ? `Máy thuộc ca kiểm tra bị bỏ qua: ${result.skipped.join(", ")}`
                 : ""].filter(Boolean).join("\n")
            + "\n\nThầy kiểm tra bảng trạng thái khóa ở menu Khóa/Chặn, hoặc bấm lại và chọn “Giữ nguyên” nếu vẫn muốn rời phòng.",
        });
        return "stay";
      }
      return "unlock";
    }

