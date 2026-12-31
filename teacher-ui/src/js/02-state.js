    const DEFAULT_ROWS = ["Dãy 1", "Dãy 2"];
    const DEFAULT_STATIONS = [
      { uid: "s1", machineId: "MAY01", machine_number: "01", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 01", row: "Dãy 1", student: "Nguyễn Minh Anh", mac: "AA:BB:CC:DD:EE:01", appType: "python", appName: "Python IDLE", app: "Python IDLE — bai1.py", runningApps: ["pythonw.exe (bai1.py)", "explorer.exe"], cpu: 18, ram: 42, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s2", machineId: "MAY02", machine_number: "02", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 02", row: "Dãy 1", student: "Trần Quốc Bảo", mac: "AA:BB:CC:DD:EE:02", appType: "word", appName: "Word", app: "Word — BaoCao.docx", runningApps: ["WINWORD.EXE (BaoCao.docx)", "UnikeyNT.exe"], cpu: 24, ram: 51, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" },
      { uid: "s3", machineId: "MAY03", machine_number: "03", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 03", row: "Dãy 1", student: "Lê Ngọc Diệp", mac: "AA:BB:CC:DD:EE:03", appType: "scratch", appName: "Scratch 3", app: "Scratch 3 — ThuatToan.sb3", runningApps: ["Scratch 3.exe (ThuatToan.sb3)", "notepad.exe"], cpu: 31, ram: 56, status: "hand", hand: true, alert: false, locked: false, blank: false, submitted: false, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s4", machineId: "MAY04", machine_number: "04", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 04", row: "Dãy 1", student: "Phạm Gia Huy", mac: "AA:BB:CC:DD:EE:04", appType: "excel", appName: "Excel", app: "Excel — BangDiem.xlsx", runningApps: ["EXCEL.EXE (BangDiem.xlsx)", "UnikeyNT.exe"], cpu: 15, ram: 39, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" },
      { uid: "s5", machineId: "MAY05", machine_number: "05", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 05", row: "Dãy 1", student: "Võ Tuấn Kiệt", mac: "AA:BB:CC:DD:EE:05", appType: "chrome_blocked", appName: "Chrome", app: "Chrome — [Chặn YouTube]", runningApps: ["chrome.exe (youtube.com — CHẶN)", "WINWORD.EXE"], cpu: 46, ram: 68, status: "alert", hand: false, alert: true, locked: false, blank: false, submitted: false, hasThumb: false, violationsCount: 1, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s6", machineId: "MAY06", machine_number: "06", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 06", row: "Dãy 1", student: "Đặng Thu Hà", mac: "AA:BB:CC:DD:EE:06", appType: "ppt", appName: "PowerPoint", app: "PowerPoint — AnToanMang.pptx", runningApps: ["POWERPNT.EXE (AnToanMang.pptx)"], cpu: 22, ram: 48, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" },
      { uid: "s7", machineId: "MAY07", machine_number: "07", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 07", row: "Dãy 2", student: "Bùi Đức Long", mac: "AA:BB:CC:DD:EE:07", appType: "word", appName: "Đang khóa", app: "Đã khóa màn hình bởi GV", runningApps: ["MayTram.exe (Đang khóa)"], cpu: 9, ram: 33, status: "locked", hand: false, alert: false, locked: true, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s8", machineId: "MAY08", machine_number: "08", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 08", row: "Dãy 2", student: "Hoàng Thảo My", mac: "AA:BB:CC:DD:EE:08", appType: "python", appName: "Python IDLE", app: "Python IDLE — vonglap.py", runningApps: ["pythonw.exe (vonglap.py)", "chrome.exe (SGK)"], cpu: 19, ram: 44, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" },
      { uid: "s9", machineId: "MAY09", machine_number: "09", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 09", row: "Dãy 2", student: "Ngô Khánh Nam", mac: "AA:BB:CC:DD:EE:09", appType: "word", appName: "Word", app: "Word — ThucHanh8.docx", runningApps: ["WINWORD.EXE (ThucHanh8.docx)"], cpu: 27, ram: 49, status: "hand", hand: true, alert: false, locked: false, blank: false, submitted: false, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s10", machineId: "MAY10", machine_number: "10", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 10", row: "Dãy 2", student: "Đỗ Phương Nhi", mac: "AA:BB:CC:DD:EE:10", appType: "excel", appName: "Excel", app: "Excel — HamIF.xlsx", runningApps: ["EXCEL.EXE (HamIF.xlsx)"], cpu: 14, ram: 37, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" },
      { uid: "s11", machineId: "MAY11", machine_number: "11", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 11", row: "Dãy 2", student: "Phan Anh Quân", mac: "AA:BB:CC:DD:EE:11", appType: "scratch", appName: "Scratch 3", app: "Scratch 3 — GameTin7.sb3", runningApps: ["Scratch 3.exe (GameTin7.sb3)"], cpu: 35, ram: 58, status: "online", hand: false, alert: false, locked: false, blank: false, submitted: true, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Lẻ" },
      { uid: "s12", machineId: "MAY12", machine_number: "12", chat_enabled: false, bubble_enabled: false, bubble_locked: false, id: "MÁY 12", row: "Dãy 2", student: "(Chưa đăng nhập)", mac: "AA:BB:CC:DD:EE:12", appType: "offline", appName: "Ngoại tuyến", app: "Ngoại tuyến", runningApps: [], cpu: 0, ram: 0, status: "offline", hand: false, alert: false, locked: false, blank: false, submitted: false, hasThumb: false, violationsCount: 0, collectedFiles: [], mode: "normal", examSet: "Đề Chẵn" }
    ];

    let liveMode = false;
    let forceDemoPreview = false;
    let serverInfo = null;
    let pollTimer = null;
    let reconnectTimer = null;
    let remotePollTimer = null;
    let remoteMachineId = null;
    let layoutSaveTimer = null;
    let thumbTick = Date.now();
    const seenAckKeys = new Set();
    const seenViolationKeys = new Set();
    const seenConnEventIds = new Set();
    let pollPromise = null;        // in-flight pollLiveServer(), prevents overlap
    let manualPollQueued = false;  // manual scan requested while a poll was running
    let lastGridHtml = null;       // last HTML written to #pc-grid-root (skip no-op rewrites)
    let currentFirewallState = null;   // "ok" | "missing" | "blocked" | "unknown" | null (chưa kiểm tra)
    let currentFirewallMessage = "";
    let firewallWarnedKey = null;      // last non-ok state+message already written to the class log
    let firewallRepairInFlight = false;

    let liveMeta = {
      rows: [...DEFAULT_ROWS],
      machines: {}, // machineId -> { id, row, order, mac, hostname, student, examSet }
      order: []     // ordered list of machineIds
    };
    // Active room profile id (null until /api/rooms first answers) and a
    // switch epoch: async work started for the previous room (poll,
    // layout load/save, thumbnails) checks the epoch and discards its
    // result instead of leaking the old room into the new one.
    let activeRoomId = null;
    let roomSwitchEpoch = 0;
    let editLayoutMode = false;
    // Layout is stored per room so switching rooms never shows the
    // previous room's rows/machine numbers. Before the room is known
    // the legacy single key is used; it is migrated on first adoption.
    function liveLayoutKey(roomId = activeRoomId) {
      return roomId ? `${LIVE_LAYOUT_KEY}:${roomId}` : LIVE_LAYOUT_KEY;
    }

    let rows = [...DEFAULT_ROWS];
    let stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));

    // Inline SVG icons (sprite in the page body): no emoji glyphs, so the
    // teacher PC never shows tofu boxes for missing emoji fonts.
    function icon(name, cls = "") {
      return `<svg class="ic ${cls}" aria-hidden="true"><use href="#i-${name}"></use></svg>`;
    }
    function setBtnLabel(el, iconName, text) {
      if (el) el.innerHTML = icon(iconName) + escapeHtml(text);
    }
    // The card name is the Windows user name of the student PC. The server
    // reports it as user_name (kept from the agent Hello, whose
    // student_name starts as USERNAME); check-in later overwrites
    // student_name with "Họ tên (Lớp)", so never fall back to hostname /
    // machine id (that duplicated e.g. DELL7270 on the card).
    function stationUserName(s) {
      if (!s) return "";
      const host = String(s.hostname || "").trim().toLowerCase();
      const mid = String(s.machineId || "").trim().toLowerCase();
      const candidates = [s.user_name, s.userName, s.username, s.student_name, s.student];
      for (const c of candidates) {
        const v = String(c || "").trim();
        if (!v || /^\(.*\)$/.test(v)) continue;
        const low = v.toLowerCase();
        if (low === host || low === mid) continue;
        return v;
      }
      return "";
    }
    function stationDisplayName(s) {
      return stationUserName(s) || (s && s.status === "offline" ? "(Ngoại tuyến)" : "(Chưa có tên user)");
    }
    function closeAllMenus(exceptId = "") {
      document.querySelectorAll(".menu-panel").forEach(p => {
        if (p.id !== exceptId) p.classList.add("hidden");
      });
      document.querySelectorAll("[data-menu-btn]").forEach(b => {
        if (b.dataset.menuBtn !== exceptId) b.setAttribute("aria-expanded", "false");
      });
    }
    // Only ONE menu/panel open at a time (teacher feedback 27/12/2026:
    // the Rules panel stayed open under the Power menu). Every opener
    // routes through closeAllPopups(exceptId) before showing its own.
    const POPUP_PANEL_IDS = ["communication-panel", "rules-panel",
      "attendance-panel", "apps-panel", "rooms-panel", "pairing-panel", "schedule-panel", "update-panel", "right-drawer", "left-sidebar",
      "layout-editor", "server-detail"];
    function closeAllPopups(exceptId = "", options = {}) {
      closeAllMenus(exceptId);
      POPUP_PANEL_IDS.forEach(id => {
        if (id === exceptId) return;
        const el = document.getElementById(id);
        if (el) el.classList.add("hidden");
      });
      if (exceptId !== "left-sidebar") setLeftSidebarVisible(false);
      if (exceptId !== "launch-fleet-modal") closeLaunchFleetModal();
      if (exceptId !== "mobile-lan-modal" && typeof closeMobileLanModal === "function") closeMobileLanModal();
      if (exceptId !== "broadcast-modal" && typeof closeBroadcastModal === "function") closeBroadcastModal();
      if (exceptId !== "mobile-drawer" && typeof closeMobileDrawer === "function") closeMobileDrawer();
      // Opening another menu/panel/modal (or pressing Escape) leaves
      // edit mode too: otherwise cards stayed draggable with edit bars
      // while the layout editor was gone. But a plain outside click
      // only closes popups — it must NOT end the editing session, or
      // clicking a card's name field / row select / move / remove
      // buttons (all inside the grid, not inside a popup) kicked the
      // teacher out of "Chỉnh sơ đồ" on the first click. That path
      // passes keepEditLayout and exceptId="layout-editor" so the
      // editor panel stays open with the edit bars. Opening the
      // editor itself also passes exceptId="layout-editor".
      const keepEditLayout = !!(options && options.keepEditLayout)
        || exceptId === "layout-editor";
      if (!keepEditLayout && editLayoutMode) {
        editLayoutMode = false;
        setBtnLabel(document.getElementById("btn-edit-layout"),
          "layout", "Sắp xếp dãy & số máy");
        saveLayoutToStorage(false);
        renderGrid();
      }
      hideHoverPreview();
    }
    function toggleMenu(id) {
      hideHoverPreview();
      const panel = document.getElementById(id);
      if (!panel) return;
      if (id === "menu-files" && panel.classList.contains("hidden")) {
        loadFilePaths();
      }
      const willOpen = panel.classList.contains("hidden");
      if (willOpen) closeAllPopups(id); else closeAllMenus();
      panel.classList.toggle("hidden", !willOpen);
      const btn = document.querySelector(`[data-menu-btn="${CSS.escape(id)}"]`);
      if (btn) btn.setAttribute("aria-expanded", willOpen ? "true" : "false");
    }
    function toggleServerDetail(ev) {
      if (ev) ev.stopPropagation();
      const detail = document.getElementById("server-detail");
      if (detail) detail.classList.toggle("hidden");
    }
    function openOverlayPanel(id) {
      closeAllPopups(id);
      const el = document.getElementById(id);
      if (el) el.classList.remove("hidden");
    }
    function closeOverlayPanel(id) {
      const el = document.getElementById(id);
      if (el) el.classList.add("hidden");
    }

    function escapeHtml(str) {
      return String(str ?? "")
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;")
        .replace(/'/g, "&#39;");
    }

    // Tham số dữ liệu nội suy vào handler inline dạng
    // decodeURIComponent('...'): encodeURIComponent KHÔNG mã hóa dấu
    // nháy đơn, nên tên file như O'Brien.docx sẽ đóng chuỗi JavaScript
    // sớm và làm nút chết. Mã hóa thêm dấu nháy đơn; decodeURIComponent
    // ở phía handler khôi phục đúng giá trị gốc (kể cả khoảng trắng,
    // Unicode, dấu ngoặc kép và dấu gạch chéo ngược đã được mã hóa).
    function encodeInlineArg(value) {
      return encodeURIComponent(String(value ?? "")).replace(/'/g, "%27");
    }

    function parseLiveMetaInto(raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed.rows) && parsed.rows.length) liveMeta.rows = parsed.rows;
      if (parsed.machines && typeof parsed.machines === "object") liveMeta.machines = parsed.machines;
      if (Array.isArray(parsed.order)) liveMeta.order = parsed.order;
    }

    // Initial load, before the active room is known: legacy single key.
