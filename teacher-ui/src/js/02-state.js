    // Demo và thật dùng CHUNG một giao diện/code: Demo chỉ thay dữ liệu
    // thật bằng phòng mẫu 40 máy (4 dãy x 10) có đủ trường như máy thật
    // do mergeLiveStations() tạo (user_name/student/hostname/mac/
    // peerAddr/runningApps/cpu/ram/rules/usb/checkin/collected/update)
    // để lưới, menu, lọc, thanh lệnh, bảng khóa, App đang mở, điểm danh
    // và nhật ký chạy cùng đường code với Live. Ảnh màn hình, file, QR/
    // PIN, tường lửa và ca thi thật không giả lập được: các panel đó ghi
    // rõ "Demo · dữ liệu giả" và lệnh chỉ mô phỏng tại chỗ.
    const DEMO_MACHINE_COUNT = 40;
    const DEMO_LAYOUT_VERSION = 2;
    const DEFAULT_ROWS = ["Dãy 1", "Dãy 2", "Dãy 3", "Dãy 4"];
    const DEMO_STUDENT_NAMES = [
      "Nguyễn Minh Anh", "Trần Quốc Bảo", "Lê Ngọc Diệp", "Phạm Gia Huy",
      "Võ Tuấn Kiệt", "Đặng Thu Hà", "Bùi Đức Long", "Hoàng Thảo My",
      "Ngô Khánh Nam", "Đỗ Phương Nhi", "Phan Anh Quân", "Vũ Thanh Sơn",
      "Trịnh Mai Trang", "Lý Văn Tùng", "Hồ Ngọc Uyên", "Dương Khánh Vy",
      "Tạ Đức Anh", "Chu Thanh Bình", "Đinh Ngọc Châu", "Lương Văn Dũng",
      "Mai Thanh Hằng", "Nguyễn Đức Hiệp", "Phạm Ngọc Khánh", "Trần Văn Lâm",
      "Lê Thanh Mai", "Hoàng Đức Minh", "Võ Ngọc Ngân", "Đặng Văn Phúc",
      "Bùi Thanh Quyên", "Ngô Đức Sang", "Đỗ Ngọc Thảo", "Phan Văn Tiến",
      "Vũ Ngọc Trâm", "Trịnh Đức Tuấn", "Lý Thanh Uyên", "Hồ Văn Vinh",
      "Dương Ngọc Xuân", "Tạ Thanh Yên", "Chu Đức Zũng", "Đinh Ngọc Ánh"
    ];
    // Ứng dụng thật của phòng Tin (không có Python): Office, Scratch,
    // LibreOffice, trình duyệt học tập.
    const DEMO_APP_PROFILES = [
      { appType: "word", appName: "Word", app: "Word — BaiThucHanh.docx", runningApps: ["WINWORD.EXE (BaiThucHanh.docx)", "UnikeyNT.exe"] },
      { appType: "excel", appName: "Excel", app: "Excel — BangDiem.xlsx", runningApps: ["EXCEL.EXE (BangDiem.xlsx)", "UnikeyNT.exe"] },
      { appType: "ppt", appName: "PowerPoint", app: "PowerPoint — AnToanMang.pptx", runningApps: ["POWERPNT.EXE (AnToanMang.pptx)"] },
      { appType: "scratch", appName: "Scratch 3", app: "Scratch 3 — ThuatToan.sb3", runningApps: ["Scratch 3.exe (ThuatToan.sb3)"] },
      { appType: "word", appName: "LibreOffice Writer", app: "LibreOffice Writer — BaoCao.odt", runningApps: ["soffice.bin (BaoCao.odt)"] },
      { appType: "excel", appName: "LibreOffice Calc", app: "LibreOffice Calc — HamIF.ods", runningApps: ["soffice.bin (HamIF.ods)"] },
      { appType: "browser", appName: "Chrome", app: "Chrome — SGK Tin học 7 (trang học tập)", runningApps: ["chrome.exe (SGK Tin học 7)", "WINWORD.EXE"] },
      { appType: "browser", appName: "Microsoft Edge", app: "Microsoft Edge — Bài học trực tuyến của trường", runningApps: ["msedge.exe (Bài học trực tuyến)"] },
      { appType: "ppt", appName: "LibreOffice Impress", app: "LibreOffice Impress — Nhom2.odp", runningApps: ["soffice.bin (Nhom2.odp)"] },
      { appType: "word", appName: "Word", app: "Word — ThucHanh8.docx", runningApps: ["WINWORD.EXE (ThucHanh8.docx)", "explorer.exe"] }
    ];
    function buildDemoStations() {
      const handAt = new Set([3, 9, 18]);
      const alertAt = new Map([[5, 2], [14, 1], [27, 3]]);
      const lockedAt = new Set([7, 22]);
      const blankAt = new Set([16]);
      const offlineAt = new Set([12, 29, 38]);
      const checkinAt = new Set([11, 24, 33]);
      const messageAt = new Map([[9, "Thầy ơi, máy em không lưu được bài ạ"],
        [31, "Em đã làm xong câu 2 rồi ạ"]]);
      const chatAt = new Set([9, 15, 21, 31, 36]);
      return Array.from({ length: DEMO_MACHINE_COUNT }, (_, i) => {
        const n = i + 1;
        const num = String(n).padStart(2, "0");
        const offline = offlineAt.has(n);
        const locked = lockedAt.has(n);
        const blank = blankAt.has(n);
        const alert = alertAt.has(n);
        const hand = handAt.has(n);
        const checkin = checkinAt.has(n);
        const profile = DEMO_APP_PROFILES[i % DEMO_APP_PROFILES.length];
        const submitted = !offline && !checkin && (n % 5 !== 0) && !alert;
        const collectedFiles = submitted
          ? [{ name: `BaiLam_May${num}.docx`, size_bytes: 18432 + n * 731 }]
          : [];
        const rules = offline
          ? { internet_lock: null, app_lock: null, sensitive_keywords: null, coccoc_lock: null }
          : {
              // Mặc định phòng thật: SafeGuard/từ khóa/Cốc Cốc khóa,
              // Internet mở; chỉ vài máy lệch để xem cảnh báo.
              internet_lock: [6, 17, 26].includes(n),
              app_lock: ![8, 19, 30].includes(n),
              sensitive_keywords: ![10, 24].includes(n),
              coccoc_lock: ![13, 28].includes(n)
            };
        const agentVersion = n === 34 ? "1.11.0" : (n % 9 === 0 ? "1.12.8" : "1.12.10");
        return {
          uid: `s${n}`,
          machineId: `MAY${num}`,
          id: `MÁY ${num}`,
          row: DEFAULT_ROWS[Math.floor(i / 10)],
          hostname: `PHONGTIN-${num}`,
          user_name: `hocsinh${num}`,
          student: offline ? "" : (checkin ? `hocsinh${num}` : `${DEMO_STUDENT_NAMES[i]} (7A9)`),
          mac: `02:51:4C:50:4D:${n.toString(16).toUpperCase().padStart(2, "0")}`,
          peerAddr: offline ? "" : `192.168.1.${100 + n}`,
          appType: offline ? "offline" : (n === 40 ? "clean_desktop" : profile.appType),
          appName: offline ? "Ngoại tuyến" : (locked ? "Đang khóa" : (n === 40 ? "Desktop sạch" : profile.appName)),
          app: offline ? "Ngoại tuyến (sẵn sàng Wake-on-LAN)"
            : locked ? "Đã khóa màn hình bởi GV"
            : blank ? "Màn hình đang che để chú ý nghe giảng"
            : alert ? `${profile.appName} — nội dung bị chặn, đã tự đóng và ghi nhật ký`
            : (n === 40 ? "Desktop sạch — sẵn sàng nhận lệnh mở ứng dụng" : profile.app),
          runningApps: offline ? [] : (locked || blank ? ["MayTram.exe"] : [...profile.runningApps]),
          cpu: offline ? 0 : (locked || blank ? 6 + (n % 5) : 12 + ((n * 7) % 38)),
          ram: offline ? 0 : 34 + ((n * 5) % 34),
          status: offline ? "offline" : alert ? "alert" : locked ? "locked" : hand ? "hand" : "online",
          machine_number: num,
          chat_enabled: !offline && chatAt.has(n),
          bubble_enabled: !offline && n % 8 !== 0,
          bubble_locked: !offline && n % 8 !== 0 && n % 3 === 0,
          rules,
          internet_lock: rules.internet_lock,
          app_lock: rules.app_lock,
          sensitive_keywords: rules.sensitive_keywords,
          coccoc_lock: rules.coccoc_lock,
          hand: !offline && hand,
          student_message: offline ? "" : (messageAt.get(n) || ""),
          checkin_pending: !offline && checkin,
          usb_locked: offline ? null : [6, 17, 26].includes(n),
          usb_lock_error: n === 20 ? "Demo: chưa khóa được USB (dữ liệu giả)" : "",
          agent_version: agentVersion,
          update_supported: n !== 34,
          update_state: offline ? "" : (n === 34 ? "failed" : n % 11 === 0 ? "paused" : n % 7 === 0 ? "queued" : "done"),
          update_percent: offline ? 0 : (n % 7 === 0 ? 45 : 100),
          update_message: n === 34 ? "Demo: máy mẫu bản cũ, chưa có bộ tự cập nhật"
            : (n % 11 === 0 ? "Demo: đang tạm dừng cập nhật mẫu" : ""),
          collected_dir: submitted ? "Demo\\BaiDaThu (dữ liệu giả)" : "",
          last_collect_summary: submitted
            ? { file_count: collectedFiles.length, total_bytes: collectedFiles[0].size_bytes, collected_dir: "Demo\\BaiDaThu (dữ liệu giả)" }
            : null,
          alert: !offline && alert,
          locked: !offline && locked,
          blank: !offline && blank,
          submitted,
          collectedFiles,
          hasThumb: false,
          thumbSize: 0,
          thumbFormat: "jpeg",
          thumbSeq: 0,
          thumbMissingSince: 0,
          thumbSeqSince: 0,
          violationsCount: alert ? alertAt.get(n) : 0,
          lastAck: null,
          mode: "normal",
          examSet: n % 2 === 1 ? "Đề Lẻ" : "Đề Chẵn"
        };
      });
    }
    const DEFAULT_STATIONS = buildDemoStations();

    let liveMode = false;
    let forceDemoPreview = false;
    // Đang Live mà mất Server LAN: giữ nguyên lưới thật gần nhất ở
    // trạng thái mất kết nối, KHÔNG tự chuyển sang Demo. Demo chỉ mở
    // khi giáo viên tự chọn (explicitDemoChoice).
    let liveDisconnected = false;
    let lastLiveDataAt = null;
    let explicitDemoChoice = false;
    let liveSnapshotRows = null;
    let liveSnapshotStations = null;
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
