    // === KIỂM TRA TRÊN PHÒNG MÁY (exam đợt 2: multi/matching/nhóm/ảnh, sẵn sàng chi tiết, chuyển máy, vi phạm, sửa đáp án, phúc khảo, thống kê) ===
    // Contract API (agent chính nối http_api vào ExamManager):
    //   GET  /api/exam/list            -> {ok, exams:[{id,title,subject,grade,question_count,essay_count,total_milli}]}
    //   POST /api/exam/preview {title,subject,grade,text}
    //                                  -> {ok,errors:[],questions:[{id,kind,text,options:[{id,text}],correct:[],points,points_milli}]}
    //   POST /api/exam/save    {title,subject,grade,text} -> {ok,id}
    //   POST /api/exam/delete  {id}    -> {ok}
    //   GET  /api/exam/status          -> {ok, session:null|{id,exam_id,title,subject,grade,class_name,state,
    //                                        started_unix,ends_unix,remaining_secs,duration_mins,show_score,
    //                                        lock_internet,question_count,max_milli,summary:{total,ready,submitted,
    //                                        pending_essay},students:[{student_id,name,machine_id,online,exam_cap,
    //                                        version,ready,readiness,seq,answered,total_questions,submitted,
    //                                        submitted_unix,focus,last_seen_unix,collect_requested,auto_milli,
    //                                        essay_milli,total_milli,max_milli,pending_essay,score10}]}}
    //   POST /api/exam/start   {exam_id,class_name,duration_mins,show_score,lock_internet,
    //                           roster:[{student_id,name,machine_id}]} -> {ok,session_id,sent,not_ready:[]}
    //   POST /api/exam/extend  {mins}  -> {ok}
    //   POST /api/exam/collect {machine_id?} -> {ok}   (thiếu machine_id = thu cả lớp)
    //   POST /api/exam/finish  {}      -> {ok}
    //   POST /api/exam/reopen  {machine_id} -> {ok}
    //   POST /api/exam/lobby-open|close|start {} ; lobby-assign {student_id,machine_id,confirm}
    //   POST /api/exam/lobby-unlock {student_id} ; lobby-attendance {student_id,attendance_status}
    //   GET  /api/exam/essay-queue     -> {ok, items:[{machine_id,student_id,name,qid,question_text,max_milli,
    //                                        answer_text,points_milli,comment,submitted}]}
    //   POST /api/exam/essay-score {machine_id,qid,points_milli,comment} -> {ok}
    //   GET  /api/exam/export.xlsx | /api/exam/export.csv -> file tải về
    // Lỗi: HTTP lỗi hoặc {ok:false,error:"..."} (riêng preview trả 200 kèm
    // ok:false + errors[] để hiện đủ lỗi đề cho giáo viên sửa một lượt).
    if (typeof POPUP_PANEL_IDS !== "undefined" && !POPUP_PANEL_IDS.includes("exam-panel")) {
      POPUP_PANEL_IDS.push("exam-panel");
    }
    let examState = { exams: [], roster: [], session: null, essayItems: [], practicalItems: [], practicalStarterFiles: [], practicalFolder: "", images: [], violations: [], sessionQuestions: [], keyHistory: [], stats: null, bankFilterIds: null, bankPackageB64: "", gradingFileB64: "", bankPackageName: "", bankPreview: null, transferSelections: {}, lobbySelections: {}, drafts: {}, editingExamId: "", sessions: [], activeTab: "questions" };
    function examDraftKey(kind, machineId, itemId) { return `${(examState.session && examState.session.id) || "no-session"}|${kind}|${machineId}|${itemId}`; }
    function examDraft(key, fallback) { return Object.prototype.hasOwnProperty.call(examState.drafts, key) ? examState.drafts[key] : fallback; }
    function examSaveDraft(key, value) { examState.drafts[key] = value; }
    function examClearDraftsForSession() { const prefix = `${(examState.session && examState.session.id) || "no-session"}|`; for (const key of Object.keys(examState.drafts)) if (key.startsWith(prefix)) delete examState.drafts[key]; }
    let examPollTimer = null;
    const EXAM_KIND_LABELS = { mcq: "Trắc nghiệm", multi: "Nhiều đáp án", matching: "Ghép nối", true_false: "Đúng/Sai", fill: "Điền khuyết", essay: "Tự luận" };

    // Ảnh nhúng hiện tại của ô soạn đề (trích từ Word). Chỉ gửi ảnh còn
    // mốc [[IMG:id]] trong văn bản để sửa đề không mang ảnh thừa.
    function examCurrentImages(text) {
      const used = new Set();
      const re = /\[\[IMG:([A-Za-z0-9_-]+)\]\]/g;
      let m;
      while ((m = re.exec(text || "")) !== null) used.add(m[1]);
      return (examState.images || []).filter(img => used.has(img.id));
    }
    function examRichText(text, images) {
      let html = escapeHtml(text || "").replace(/\n/g, "<br>");
      for (const img of images || []) {
        const marker = `[[IMG:${img.id}]]`;
        const tag = `<img alt="Hình minh họa" style="max-width:100%;max-height:320px;display:block;margin:.4rem auto;border-radius:.5rem" src="data:${escapeHtml(img.mime)};base64,${img.data_b64}">`;
        html = html.split(marker).join(tag);
      }
      return html;
    }

    function examSetStatus(text, isError = false) {
      const el = document.getElementById("exam-status");
      if (!el) return;
      el.textContent = text || "";
      el.style.color = isError ? "#b91c1c" : "";
      el.style.fontWeight = isError ? "700" : "";
    }

    function examIsDemo() { return !liveMode || forceDemoPreview; }
    function examRequireLive() {
      if (examIsDemo()) {
        examSetStatus("Demo · dữ liệu giả: panel Kiểm tra đang hiện đề/ca/bài mẫu cùng bố cục thật; lệnh chỉ mô phỏng tại chỗ, không gửi máy thật và không chạm dữ liệu thật.", true);
        return false;
      }
      return true;
    }
    function examDemoStatus(text) {
      examSetStatus(`[Demo] ${text} (dữ liệu giả, không chạm dữ liệu/máy thật).`);
    }

    // Cùng mẫu fetch + authHeaders như scheduleRequest; preview cần đọc cả
    // thân ok:false nên có allowOkFalse.
    async function examApi(path, body = null, allowOkFalse = false) {
      if (examIsDemo()) throw new Error("Demo · dữ liệu giả: không gọi máy chủ kiểm tra thật trong Demo");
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
      if (!res.ok || (data.ok === false && !allowOkFalse)) {
        const detail = data.error || (Array.isArray(data.errors) ? data.errors.join("\n") : "");
        throw new Error(detail || `HTTP ${res.status}`);
      }
      return data;
    }

    function examPanelIsOpen() {
      const panel = document.getElementById("exam-panel");
      return !!panel && !panel.classList.contains("hidden");
    }

    const EXAM_TABS = ["questions", "sessions", "organize", "grading", "summary"];
    function examSwitchTab(tab, focusButton = false) {
      if (!EXAM_TABS.includes(tab)) tab = "questions";
      examState.activeTab = tab;
      for (const key of EXAM_TABS) {
        const panel = document.getElementById(`exam-tab-${key}`);
        const button = document.getElementById(`exam-tab-btn-${key}`);
        if (panel) panel.classList.toggle("hidden", key !== tab);
        if (button) {
          button.classList.toggle("panel-btn-primary", key === tab);
          button.setAttribute("aria-selected", key === tab ? "true" : "false");
          button.tabIndex = key === tab ? 0 : -1;
          if (focusButton && key === tab) button.focus();
        }
      }
      if (tab === "summary") renderExamSummary();
      if (tab === "grading" && examState.session && liveMode && !forceDemoPreview) {
        loadExamEssay(); loadExamPractical();
      }
    }
    function examTabKeydown(event, tab) {
      const idx = EXAM_TABS.indexOf(tab);
      let next = null;
      if (event.key === "ArrowRight") next = EXAM_TABS[(idx + 1) % EXAM_TABS.length];
      else if (event.key === "ArrowLeft") next = EXAM_TABS[(idx + EXAM_TABS.length - 1) % EXAM_TABS.length];
      else if (event.key === "Home") next = EXAM_TABS[0];
      else if (event.key === "End") next = EXAM_TABS[EXAM_TABS.length - 1];
      if (next) { event.preventDefault(); examSwitchTab(next, true); }
    }
    function examSessionStateLabel(session) {
      if (!session) return "Chưa chọn ca";
      return {
        waiting: session.lobby_open ? "Phòng chờ đang mở" : "Chờ mở ca",
        running: "Đang làm bài", paused: "Đang tạm dừng", expired: "Hết giờ, đang thu bài",
        closing: "Đang thu và kiểm chứng bài", finished: "Đã thu bài",
      }[session.state] || session.state || "Chưa rõ trạng thái";
    }
    function renderExamSessionBanner() {
      const banner = document.getElementById("exam-session-banner");
      if (!banner) return;
      if (examIsDemo() && !(examState.session && examState.session.demo)) {
        banner.textContent = "Demo · dữ liệu giả: đang nạp ca mẫu; đề/ca thi/bài làm thật không hiện và không chạy trong Demo.";
        return;
      }
      const session = examState.session;
      if (!session) {
        banner.textContent = "Chưa chọn ca kiểm tra. Bắt đầu ở tab Ra đề & Ngân hàng, rồi tạo ca ở tab Ca thi.";
        return;
      }
      const sum = session.summary || {};
      const pending = (sum.pending_essay || 0) + (sum.practical_pending || 0);
      banner.innerHTML = `${session.demo ? "<strong>Demo · dữ liệu giả.</strong> " : ""}<strong>Ca đang chọn:</strong> ${escapeHtml(session.title || "")} · Lớp ${escapeHtml(session.class_name || "")} · <strong>${escapeHtml(examSessionStateLabel(session))}</strong> · Đã nộp ${sum.submitted ?? 0}/${sum.total ?? 0}` +
        (pending ? ` · Chờ chấm ${pending} mục` : " · Không còn mục chờ chấm") +
        (session.state === "waiting" ? ` · Đã xác nhận danh tính ${sum.lobby_confirmed ?? 0}/${sum.lobby_present ?? 0} có mặt` : "") +
        (["running", "paused", "expired", "closing"].includes(session.state) ? ` · Còn ${examClock(session.remaining_secs)}` : "");
    }

    // ---------- Dải trạng thái ca + khóa lệnh cấm khi thi ----------
    // Dải trạng thái nằm NGOÀI panel Kiểm tra (dưới thanh công cụ) và
    // tự làm mới kể cả khi panel đóng, để thầy luôn thấy ca đang chạy
    // và lệnh nào đang bị khóa. Nguồn dữ liệu là API đã có:
    // GET /api/exam/sessions (mọi ca, kể cả ca lưu riêng/phòng khác) +
    // GET /api/exam/status (ca đang chọn, kèm máy của từng học sinh).
    // Máy chủ vẫn là nơi chặn thật (409 + exam_blocker, lệnh cả phòng
    // bỏ qua máy thuộc ca); giao diện chỉ làm mờ/khóa trước cho rõ:
    // - Phạm vi cả phòng: lệnh cấm làm mờ + ghi chú máy thuộc ca sẽ tự
    //   bị bỏ qua, máy còn lại vẫn nhận lệnh (không khóa hẳn).
    // - Chọn riêng máy thuộc ca chưa thu đủ: lệnh cấm khóa thật.
    // - Chọn riêng máy ngoài ca: lệnh vẫn dùng bình thường.
    let examGuardSessions = [];
    let examGuardActiveSession = null;
    let examGuardPollTimer = null;
    let examGuardApplying = false;
    let examGuardStripBound = false;

    function examGuardEffectiveState(session, nowSec = Math.floor(Date.now() / 1000)) {
      if (!session) return "";
      // Ca lưu riêng quá giờ không qua expire của ca đang chọn: báo
      // đúng "hết giờ" thay vì "đang làm bài" như máy chủ.
      if (session.state === "running" && Number(session.ends_unix || 0) > 0
          && nowSec >= Number(session.ends_unix)) return "expired";
      return session.state || "";
    }
    function examGuardIsBlocking(session) {
      const state = examGuardEffectiveState(session);
      return (state === "waiting" && !!session.lobby_open)
        || ["running", "paused", "expired", "closing"].includes(state);
    }
    function examGuardStateLabel(session) {
      const state = examGuardEffectiveState(session);
      return {
        waiting: session && session.lobby_open ? "Phòng chờ đang mở" : "Chờ mở ca",
        running: "Đang làm bài", paused: "Đang tạm dừng",
        expired: "Hết giờ, chờ thu bài", closing: "Đang thu bài",
        finished: "Đã kết thúc",
      }[state] || state || "Chưa rõ trạng thái";
    }
    function examCurrentRoomName() {
      return (typeof serverInfo !== "undefined" && serverInfo && serverInfo.room_name) || "";
    }
    function examGuardInCurrentRoom(session) {
      const room = examCurrentRoomName();
      return !session.room_name || !room || session.room_name === room;
    }
    function examGuardBlockingSessions() {
      return examGuardSessions.filter(s => examGuardIsBlocking(s) && examGuardInCurrentRoom(s));
    }
    function examStudentFullyCollected(session, student) {
      if (!student || student.attendance_status === "absent"
          || student.attendance_status === "exempt") return true;
      if (!student.submitted) return false;
      if (!session || !session.practical_enabled) return true;
      return ["submitted", "collected", "deleted"].includes(student.practical_status)
        && !!student.practical_complete
        && !(Array.isArray(student.practical_missing) && student.practical_missing.length);
    }
    // Máy được bảo vệ ở phòng hiện tại. Ca đang chọn: biết đúng từng
    // máy từ /api/exam/status (phòng chờ: mọi máy đang kết nối của
    // phòng, như máy chủ). Ca lưu riêng chưa thu xong: API danh sách
    // ca không kèm mã máy nên đánh dấu unknown để khóa thận trọng khi
    // thầy chọn riêng máy, thay vì đoán máy nào thuộc ca.
    function examGuardProtected() {
      const ids = new Set();
      let unknown = false;
      const active = (examState.session && examGuardIsBlocking(examState.session)
          && examGuardInCurrentRoom(examState.session))
        ? examState.session
        : (examGuardActiveSession && examGuardIsBlocking(examGuardActiveSession)
            && examGuardInCurrentRoom(examGuardActiveSession)
          ? examGuardActiveSession : null);
      if (active) {
        if (examGuardEffectiveState(active) === "waiting" && active.lobby_open) {
          stations.filter(s => s.status !== "offline" && s.machineId)
            .forEach(s => ids.add(s.machineId));
        } else {
          (active.students || []).forEach(student => {
            const mid = String(student.machine_id || "").trim();
            if (mid && !examStudentFullyCollected(active, student)) ids.add(mid);
          });
        }
      }
      const activeId = active ? active.id : "";
      examGuardBlockingSessions().forEach(session => {
        if (session.id !== activeId) unknown = true;
      });
      return { ids, unknown };
    }
    function examGuardMachineProtected(machineId) {
      if (examIsDemo()) return false;
      if (!machineId || !examGuardBlockingSessions().length) return false;
      const prot = examGuardProtected();
      return prot.ids.has(machineId) || prot.unknown;
    }
    function examGuardScope() {
      const blocking = examGuardBlockingSessions();
      if (!blocking.length || !liveMode || forceDemoPreview) return { mode: "none", blocking };
      const label = blocking.map(s => `lớp ${s.class_name || ""} (${examGuardStateLabel(s)})`).join(", ");
      const explicit = selectedUids.size > 0 && !selectAllExplicit;
      if (!explicit) return { mode: "caution", blocking, label };
      const prot = examGuardProtected();
      const selectedIds = stations
        .filter(s => selectedUids.has(s.uid) && s.status !== "offline" && s.machineId)
        .map(s => s.machineId);
      const hit = selectedIds.filter(id => prot.ids.has(id));
      if (hit.length) {
        return { mode: "blocked", blocking, label, hit,
          reason: `máy đã chọn (${hit.join(", ")}) thuộc ca kiểm tra ${label} chưa thu đủ bài.` };
      }
      if (prot.unknown && selectedIds.length) {
        return { mode: "blocked", blocking, label, hit: selectedIds,
          reason: `đang có ca kiểm tra ${label} đã lưu riêng chưa thu đủ bài ở phòng này; chưa rõ máy đã chọn có thuộc ca không nên lệnh cấm tạm khóa.` };
      }
      return { mode: "none", blocking, label };
    }
    function applyExamGuardUI() {
      if (examGuardApplying) return;
      examGuardApplying = true;
      try {
        const scope = examGuardScope();
        let cleared = false;
        document.querySelectorAll("[data-exam-guard]").forEach(el => {
          if (el.id === "btn-remote-hd") return; // xử lí riêng bên dưới
          const baseTitle = String(el.title || "").split(" ⛔ Ca kiểm tra:")[0];
          el.classList.toggle("exam-guard-caution", scope.mode === "caution");
          if (scope.mode === "blocked") {
            if (!el.disabled) { el.dataset.examGuardDisabled = "1"; el.disabled = true; }
            el.setAttribute("aria-disabled", "true");
            el.title = baseTitle + ` ⛔ Ca kiểm tra: ${scope.reason} Bỏ chọn máy thuộc ca, hoặc mở đúng ca để thu/kết thúc trước.`;
          } else {
            if (el.dataset.examGuardDisabled) {
              delete el.dataset.examGuardDisabled;
              el.disabled = false;
              cleared = true;
            }
            el.removeAttribute("aria-disabled");
            el.title = baseTitle + (scope.mode === "caution"
              ? ` ⛔ Ca kiểm tra: đang có ca ${scope.label}; lệnh cả phòng sẽ tự bỏ qua máy thuộc ca, máy còn lại vẫn nhận lệnh.`
              : "");
          }
        });
        // Điều khiển HD: chỉ đúng 1 máy trực tuyến và máy đó không
        // thuộc ca chưa thu đủ (xem HD vẫn được, điều khiển thì không).
        const remoteBtn = document.getElementById("btn-remote-hd");
        if (remoteBtn) {
          const selected = (!selectAllExplicit && selectedUids.size === 1)
            ? stations.filter(s => selectedUids.has(s.uid) && s.status !== "offline") : [];
          const exactlyOne = selected.length === 1;
          const examBlocked = exactlyOne && examGuardMachineProtected(selected[0].machineId);
          remoteBtn.disabled = !exactlyOne || examBlocked;
          remoteBtn.classList.toggle("qbtn-dimmed", !exactlyOne || examBlocked);
          remoteBtn.classList.toggle("exam-guard-caution", false);
          remoteBtn.setAttribute("aria-disabled", remoteBtn.disabled ? "true" : "false");
          remoteBtn.title = examBlocked
            ? `Máy đang chọn thuộc ca kiểm tra ${scope.label || ""} chưa thu đủ bài: chưa điều khiển HD được, thầy chỉ xem màn hình (nhấp đúp thẻ máy) hoặc mở đúng ca để thu/kết thúc trước.`
            : exactlyOne
              ? "Xem và điều khiển màn hình máy đang chọn"
              : "Chọn đúng 1 máy đang trực tuyến trên lưới trước, rồi bấm Điều khiển HD";
        }
        // Vừa hết chặn: trả disabled về đúng logic gốc của từng nhóm
        // (bận gửi/đang khóa quy tắc/chưa kết nối...) thay vì mở hết.
        if (cleared && scope.mode !== "blocked") {
          if (typeof renderRulesPanel === "function") renderRulesPanel();
          if (typeof updateUsbStatus === "function") updateUsbStatus();
          if (typeof updateFilesPanel === "function") updateFilesPanel();
        }
        // Đang điều khiển HD mà ca bắt đầu/máy vào ca: hạ xuống Chỉ xem.
        if (typeof remoteControlActive !== "undefined" && remoteControlActive
            && typeof remoteMachineId !== "undefined" && remoteMachineId
            && examGuardMachineProtected(remoteMachineId)) {
          remoteControlActive = false;
          if (typeof updateRemoteControlUI === "function") updateRemoteControlUI();
          addLog("alert", " Đang có ca kiểm tra chưa thu đủ trên máy đang điều khiển HD: đã chuyển về Chỉ xem, chuột/phím không gửi tới máy học sinh nữa.");
        }
        // Bảng khóa + nút nguồn có lí do mờ riêng (chưa chọn máy,
        // không còn khóa tạm thời...) phải gộp với lí do ca thi thay
        // vì bị vòng data-exam-guard ở trên ghi đè tiêu đề.
        if (typeof renderLockStatusBoard === "function") renderLockStatusBoard();
        if (typeof updatePowerButtons === "function") updatePowerButtons();
      } finally {
        examGuardApplying = false;
      }
    }
    function examBlockerFromSession(session) {
      const currentRoom = examCurrentRoomName();
      const roomName = session.room_name || currentRoom;
      return {
        session_id: session.id,
        class_name: session.class_name || "",
        room_name: roomName,
        state: examGuardEffectiveState(session),
        state_label: examGuardStateLabel(session),
        lobby_open: !!session.lobby_open,
        active: !!session.active,
        current_room_name: currentRoom,
        open_action: roomName && currentRoom && roomName !== currentRoom
          ? "switch_room_then_open_session"
          : session.active ? "open_active_session" : "select_session",
      };
    }
    function renderExamGuardStrip() {
      const strip = document.getElementById("exam-guard-strip");
      if (!strip) return;
      const nowSec = Math.floor(Date.now() / 1000);
      const visible = (!liveMode || forceDemoPreview) ? []
        : examGuardSessions
          .filter(s => examGuardEffectiveState(s) !== "finished")
          .sort((a, b) =>
            (examGuardIsBlocking(b) - examGuardIsBlocking(a))
            || (examGuardInCurrentRoom(b) - examGuardInCurrentRoom(a))
            || String(a.class_name || "").localeCompare(String(b.class_name || "")));
      if (!visible.length) {
        strip.classList.add("hidden");
        strip.innerHTML = "";
        return;
      }
      const chips = visible.map(session => {
        const state = examGuardEffectiveState(session);
        const active = examGuardActiveSession && examGuardActiveSession.id === session.id
          ? examGuardActiveSession : null;
        const remaining = active && ["running", "paused", "expired", "closing"].includes(state)
          ? Number(active.remaining_secs || 0)
          : (Number(session.ends_unix || 0) > nowSec ? Number(session.ends_unix) - nowSec : 0);
        const submitted = active && active.summary
          ? `${active.summary.submitted ?? 0}/${active.summary.total ?? 0}`
          : `${session.submitted ?? 0}/${session.roster_count ?? 0}`;
        const roomNote = session.room_name && !examGuardInCurrentRoom(session)
          ? ` · phòng ${escapeHtml(session.room_name)}` : "";
        return `<span class="exam-guard-chip">${icon("clipboard-check", "ic-sm")}` +
          `<strong>Kiểm tra lớp ${escapeHtml(session.class_name || "")}</strong>` +
          `<span class="exam-guard-state">${escapeHtml(examGuardStateLabel(session))}</span>` +
          (["running", "paused", "expired", "closing"].includes(state)
            ? `<span>còn ${examClock(remaining)}</span>` : "") +
          `<span>đã nộp ${escapeHtml(submitted)}</span><span>${escapeHtml(session.title || "")}${roomNote}</span>` +
          `<button type="button" class="exam-guard-open" data-exam-open-session="${escapeHtml(session.id)}" title="Mở đúng ca lớp ${escapeHtml(session.class_name || "")} ở tab Tổ chức &amp; Thu bài">${icon("eye", "ic-sm")}Mở đúng ca</button></span>`;
      }).join("");
      const blockingHere = examGuardBlockingSessions().length > 0;
      strip.innerHTML = chips + (blockingHere
        ? `<span class="exam-guard-note">Lệnh cấm tới máy thuộc ca đã khóa; lệnh cả phòng tự bỏ qua máy thi.</span>`
        : "");
      strip.classList.remove("hidden");
      if (!examGuardStripBound) {
        examGuardStripBound = true;
        strip.addEventListener("click", (ev) => {
          const btn = ev.target.closest ? ev.target.closest("[data-exam-open-session]") : null;
          if (!btn) return;
          ev.stopPropagation();
          const session = examGuardSessions.find(s => s.id === btn.dataset.examOpenSession);
          if (session) openExamBlockerSession(examBlockerFromSession(session));
        });
      }
    }
    async function refreshExamGuard() {
      if (!liveMode || forceDemoPreview) {
        examGuardSessions = [];
        examGuardActiveSession = null;
        renderExamGuardStrip();
        applyExamGuardUI();
        return;
      }
      try {
        const [sessionsData, statusData] = await Promise.all([
          examApi("/api/exam/sessions"),
          examApi("/api/exam/status"),
        ]);
        examGuardSessions = Array.isArray(sessionsData.sessions) ? sessionsData.sessions : [];
        examGuardActiveSession = statusData.session || null;
        // Panel đang mở thì trạng thái ca đang chọn cũng tươi theo.
        if (examGuardActiveSession && examPanelIsOpen()
            && (!examState.session || examState.session.id === examGuardActiveSession.id)) {
          examState.session = examGuardActiveSession;
        }
      } catch (err) {
        // Mất kết nối tạm thời: giữ dải trạng thái cũ, máy chủ vẫn chặn
        // thật; vòng làm mới sau sẽ đồng bộ lại.
        return;
      }
      renderExamGuardStrip();
      applyExamGuardUI();
    }
    function startExamGuardPolling() {
      refreshExamGuard();
      if (examGuardPollTimer) clearInterval(examGuardPollTimer);
      examGuardPollTimer = setInterval(refreshExamGuard, 4000);
    }
    // Mở ĐÚNG ca đang chặn (từ dải trạng thái, banner cập nhật, hoặc
    // exam_blocker máy chủ trả về): chuyển phòng nếu ca ở phòng khác,
    // chọn đúng ca nếu là ca lưu riêng, rồi mở panel tab Tổ chức.
    async function openExamBlockerSession(blocker) {
      if (!blocker || !blocker.session_id) return;
      const currentRoom = examCurrentRoomName();
      const roomName = blocker.room_name || currentRoom;
      try {
        if (roomName && currentRoom && roomName !== currentRoom) {
          if (typeof loadRooms === "function") await loadRooms();
          const room = (typeof roomsState !== "undefined" ? roomsState : [])
            .find(r => r.name === roomName);
          if (!room) {
            await showNoticeModal({
              title: "Ca kiểm tra ở phòng khác",
              message: `Ca lớp ${blocker.class_name || ""} thuộc phòng "${roomName}", phòng đang mở là "${currentRoom}". Thầy bấm Hồ sơ phòng, chuyển sang đúng phòng "${roomName}" rồi mở ca này.`,
            });
            return;
          }
          if (!room.active) {
            await selectRoomProfile(room);
            const nowActive = (typeof roomsState !== "undefined" ? roomsState : [])
              .find(r => r.active);
            if (!nowActive || nowActive.name !== roomName) return; // thầy hủy chuyển phòng
            await refreshExamGuard();
          }
        }
        const isActive = blocker.active
          || (examState.session && examState.session.id === blocker.session_id);
        if (!isActive) {
          try {
            await examApi("/api/exam/session-select",
              { session_id: blocker.session_id, start_waiting: false });
          } catch (err) {
            // Ca khác đang chạy nên chưa chọn ca này được: báo rõ và
            // vẫn mở panel để thầy xử lí ca đang chạy trước.
            addLog("alert", ` Chưa mở được ca lớp ${blocker.class_name || ""}: ${err.message}`);
            await showNoticeModal({
              title: "Chưa mở được đúng ca này",
              message: `${err.message}\n\nThầy thu/kết thúc ca đang chạy trước, rồi bấm Mở đúng ca lớp ${blocker.class_name || ""} lại.`,
            });
          }
        }
        if (!examPanelIsOpen()) {
          await toggleExamPanel();
        } else {
          await loadExamStatus();
          await loadExamSessions();
          if (examState.session) { await loadExamEssay(); await loadExamPractical(); }
        }
        examSwitchTab("organize");
        await refreshExamGuard();
      } catch (err) {
        addLog("alert", ` Không mở được ca kiểm tra lớp ${blocker.class_name || ""}: ${err.message}`);
      }
    }
    function examSummaryRows() {
      const session = examState.session;
      if (!session) return [];
      return (session.students || []).map((student, idx) => {
        const absent = student.attendance_status === "absent";
        const exempt = student.attendance_status === "exempt";
        const pending = (student.pending_essay || 0) + (student.practical_pending || 0);
        const graded = !absent && !exempt && student.submitted && pending === 0;
        const score = Number(student.score10 || 0);
        const band = !graded ? "" : score >= 8 ? "Giỏi" : score >= 6.5 ? "Khá" : score >= 5 ? "Đạt" : "Chưa đạt";
        const status = exempt ? "Miễn thi" : absent ? "Vắng" : !student.submitted ? "Chưa nộp" : pending ? "Chờ chấm" : "Đã có điểm";
        return { ...student, index: idx + 1, absent, exempt, pending, graded, score, band, status };
      });
    }
    function renderExamSummary() {
      const dist = document.getElementById("exam-summary-distribution");
      const table = document.getElementById("exam-summary-table");
      if (!dist || !table) return;
      if (examIsDemo() && !(examState.session && examState.session.demo)) {
        dist.innerHTML = `<div class="panel-note">Demo · dữ liệu giả: đang nạp phổ điểm/bảng điểm mẫu.</div>`;
        table.innerHTML = "";
        return;
      }
      const session = examState.session;
      if (!session) {
        dist.innerHTML = `<div class="panel-note">Chưa chọn ca kiểm tra. Thầy chọn ca ở tab Ca thi rồi quay lại tab này.</div>`;
        table.innerHTML = "";
        return;
      }
      const rows = examSummaryRows();
      const graded = rows.filter(r => r.graded);
      const bands = ["Giỏi", "Khá", "Đạt", "Chưa đạt"].map(label => {
        const count = graded.filter(r => r.band === label).length;
        const pct = graded.length ? (count * 100 / graded.length).toFixed(1) : "0.0";
        return { label, count, pct };
      });
      const average = graded.length ? graded.reduce((sum, r) => sum + r.score, 0) / graded.length : null;
      const absent = rows.filter(r => r.absent).length;
      const exempt = rows.filter(r => r.exempt).length;
      const pending = rows.filter(r => r.status === "Chờ chấm").length;
      const notSubmitted = rows.filter(r => r.status === "Chưa nộp").length;
      dist.innerHTML =
        `<div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(130px,1fr));gap:.45rem">` +
        bands.map(b => `<div style="border:1px solid #cde3e9;border-radius:.7rem;background:#f8fbfc;padding:.5rem .6rem"><strong>${b.label}</strong><br><span style="font-size:1.15rem;font-weight:800">${b.count}</span> học sinh · ${b.pct}%</div>`).join("") +
        `<div style="border:1px solid #86efac;border-radius:.7rem;background:#f0fdf4;padding:.5rem .6rem"><strong>Điểm trung bình</strong><br><span style="font-size:1.15rem;font-weight:800">${average === null ? "—" : average.toFixed(2)}</span> / 10<br><span class="panel-note">Tính trên ${graded.length} bài đã có điểm</span></div>` +
        `</div><p class="panel-note">${session.demo ? "Demo · dữ liệu giả · " : ""}Ca ${escapeHtml(session.class_name || "")} · ${escapeHtml(examSessionStateLabel(session))} · Sĩ số ${rows.length} · Đã có điểm ${graded.length} · Chờ chấm ${pending} · Chưa nộp ${notSubmitted} · Vắng ${absent} · Miễn thi ${exempt}. Mốc phổ điểm: Giỏi từ 8,0; Khá từ 6,5; Đạt từ 5,0; Chưa đạt dưới 5,0.</p>`;
      table.innerHTML =
        `<table style="width:100%;border-collapse:collapse;font-size:.78rem"><thead><tr>` +
        ["STT", "Mã học sinh", "Họ tên", "Trạng thái", "Điểm tự động", "Tự luận", "Thực hành", "Thang 10", "Xếp loại"].map(h => `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem;white-space:nowrap">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        rows.map(r => `<tr style="${r.graded ? "background:#f0fdf4" : (r.absent || r.exempt ? "background:#fff7ed" : "")}">` +
          `<td style="padding:.2rem .4rem">${r.index}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(r.student_id || "")}</td>` +
          `<td style="padding:.2rem .4rem"><strong>${escapeHtml(r.name || "")}</strong></td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(r.status)}${r.pending ? ` (${r.pending} mục)` : ""}</td>` +
          `<td style="padding:.2rem .4rem">${r.absent || r.exempt ? "" : (r.auto_milli || 0) / 1000}</td>` +
          `<td style="padding:.2rem .4rem">${r.absent || r.exempt ? "" : (r.essay_milli || 0) / 1000}</td>` +
          `<td style="padding:.2rem .4rem">${session.practical_enabled && !r.absent && !r.exempt ? (r.practical_final_milli || 0) / 1000 : "—"}</td>` +
          `<td style="padding:.2rem .4rem;font-weight:800">${r.absent || r.exempt ? "" : r.score.toFixed(2) + (r.pending ? " (tạm tính)" : "")}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(r.band)}</td></tr>`).join("") +
        `</tbody></table>`;
    }
    async function examAppealAll() {
      if (examIsDemo()) { examDemoStatus("Không tải gói phúc khảo thật trong Demo; gói mẫu gồm phiếu từng học sinh, mục lục, bảng điểm và phổ điểm"); return; }
      if (!examState.session) { examSetStatus("Chưa chọn ca kiểm tra để tải gói phúc khảo cả lớp.", true); return; }
      try {
        const res = await fetch(`${API_BASE}/api/exam/appeal-all.zip`, { cache: "no-store", headers: authHeaders() });
        if (!res.ok) {
          let detail = `HTTP ${res.status}`;
          try { detail = (await res.json()).error || detail; } catch (e) {}
          throw new Error(detail);
        }
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = "goi-phuc-khao-ca-lop.zip";
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 4000);
        examSetStatus("Đã tải gói phúc khảo cả lớp: phiếu từng học sinh đúng thứ tự lớp, mục lục, bảng điểm và phổ điểm.");
      } catch (err) {
        examSetStatus(`Không tải được gói phúc khảo cả lớp: ${err.message}`, true);
      }
    }


    // ---------- Ca mẫu Demo: cùng render/nút như thật, dữ liệu giả ----------
    let examLiveStash = null;
    const EXAM_FIELD_IDS = ["exam-title","exam-subject","exam-grade","exam-level","exam-tags","exam-text","exam-select","exam-bank-query","exam-bank-filter-subject","exam-bank-filter-grade","exam-bank-filter-level","exam-bank-filter-tag","exam-bank-filter-kind","exam-bank-title","exam-bank-subject","exam-bank-grade","exam-bank-level","exam-bank-tags","exam-bank-password","exam-bank-include-answers","exam-bank-import-password","exam-bank-import-mode","exam-bank-import-duplicates","exam-class","exam-duration","exam-show-score","exam-lock-internet","exam-roster-text","exam-practical-enabled","exam-practical-theory-points","exam-practical-points","exam-practical-autosave","exam-practical-instructions","exam-practical-required","exam-practical-criteria","exam-practical-checks","exam-practical-lock-internet","exam-practical-lock-usb","exam-practical-block-apps","exam-session-select","exam-extend-mins","exam-essay-filter"];
    const EXAM_HTML_IDS = ["exam-preview","exam-bank-matches","exam-bank-import-preview","exam-readiness","exam-roster","exam-session-summary","exam-lobby-summary","exam-identity-log","exam-students","exam-violations","exam-grading-preview","exam-essay","exam-practical","exam-summary-distribution","exam-summary-table","exam-correct","exam-stats","exam-bank-history","exam-session-banner"];
    function examSnapshotDom() {
      const fields = {}, html = {};
      EXAM_FIELD_IDS.forEach(id => { const el=document.getElementById(id); if(el) fields[id]={value:el.value,checked:!!el.checked}; });
      EXAM_HTML_IDS.forEach(id => { const el=document.getElementById(id); if(el) html[id]=el.innerHTML; });
      return { fields, html };
    }
    function examRestoreDom(snap) {
      if (!snap) return;
      Object.entries(snap.fields || {}).forEach(([id,v]) => { const el=document.getElementById(id); if(el){ el.value=v.value; if("checked" in el) el.checked=!!v.checked; } });
      Object.entries(snap.html || {}).forEach(([id,v]) => { const el=document.getElementById(id); if(el) el.innerHTML=v; });
      ["exam-file","exam-bank-import-file","exam-roster-file","exam-practical-starter","exam-grading-file"].forEach(id=>{const el=document.getElementById(id); if(el) el.value="";});
    }
    function demoExamState() {
      const names = (typeof DEMO_STUDENT_NAMES !== "undefined" ? DEMO_STUDENT_NAMES : []).slice(0,12);
      const scores = [9.25,8.5,7.75,6.5,5.75,4.5,8,7,6,9,0,0];
      const students = names.map((name,i)=>{
        const n=i+1, absent=n===11, exempt=n===12, pending=n===3||n===6;
        return { student_id:`HS${String(n).padStart(2,"0")}`, name:`${name} (mẫu)`, machine_id:absent||exempt?"":`MAY${String(n).padStart(2,"0")}`, machine_number:absent||exempt?"":String(n).padStart(2,"0"), online:!absent&&!exempt, version:"1.12.10", ready:!absent&&!exempt, readiness:"ready", checks:[], seq:1, answered:absent||exempt?0:8, total_questions:8, submitted:!absent&&!exempt, collect_requested:false, focus:n===5?2:0, violations_total:n===5?1:0, violations_new:n===5?1:0, auto_milli:absent||exempt?0:2500+(i%5)*250, essay_milli:pending?0:1000, pending_essay:n===3?1:0, practical_status:absent||exempt?"not_started":"deleted", practical_files:absent||exempt?0:2, practical_auto_milli:absent||exempt?0:3500, practical_manual_milli:n===6?null:4000, practical_final_milli:absent||exempt?0:4000, practical_pending:n===6?1:0, practical_missing:[], practical_message:"", practical_warning:"", practical_inconclusive_checks:0, practical_complete:!absent&&!exempt, score10:scores[i], attendance_status:absent?"absent":exempt?"exempt":"present", identity_status:absent?"absent":exempt?"exempt":"claimed", identity_confirmed:!absent&&!exempt };
      });
      const session = { demo:true, id:"demo-ca-7a9", exam_id:"demo-de-1", title:"Kiểm tra mẫu Tin học 7 (Demo)", subject:"Tin học", grade:"7", class_name:"7A9 mẫu", state:"finished", lobby_open:false, remaining_secs:0, duration_mins:30, lock_internet:true, practical_enabled:true, theory_points_milli:5000, practical_points_milli:5000, practical_folder:"ThiThucHanh_Demo_7A9", image_count:1, key_changes:1, summary:{total:12,ready:10,submitted:10,pending_essay:1,practical_pending:1,practical_collected:10,violations_new:1,lobby_confirmed:10,lobby_present:10,lobby_unclaimed:0}, students, identity_log:[{time_text:"08:00",detail:"[Demo] 10 học sinh mẫu đã xác nhận danh tính; 1 vắng, 1 miễn thi."}] };
      return { demoSample:true, exams:[
          {id:"demo-de-1",title:"Kiểm tra mẫu Tin học 7 (Demo)",subject:"Tin học",grade:"7",level:"Hỗn hợp",tags:["mẫu","giữa kì"],question_count:8,essay_count:1,total_milli:10000,uses:2,missing_answers:0},
          {id:"demo-de-2",title:"Ôn tập mẫu mạng máy tính (Demo)",subject:"Tin học",grade:"7",level:"Thông hiểu",tags:["mẫu","mạng"],question_count:6,essay_count:0,total_milli:10000,uses:1,missing_answers:0},
          {id:"demo-de-3",title:"Thực hành mẫu Word + Excel (Demo)",subject:"Tin học",grade:"8",level:"Vận dụng",tags:["mẫu","thực hành"],question_count:4,essay_count:1,total_milli:10000,uses:0,missing_answers:0}],
        roster:students.map(s=>({student_id:s.student_id,name:s.name,machine_id:s.machine_id,attendance_status:s.attendance_status})),
        session,
        essayItems:[0,1,2,3].map(i=>({machine_id:students[i].machine_id,student_id:students[i].student_id,name:students[i].name,qid:"q8",question_index:8,question_text:"Trình bày cách bảo vệ tài khoản và dữ liệu cá nhân khi dùng mạng.",max_milli:2000,answer_text:`Bài tự luận mẫu ${i+1}: dùng mật khẩu mạnh, không chia sẻ mã xác thực, kiểm tra địa chỉ trang web và sao lưu dữ liệu quan trọng.`,points_milli:i===2?null:1500+i*100,comment:i===2?"":"Bài mẫu rõ ý",submitted:true,guide:"Mẫu: mật khẩu mạnh 0,5; xác thực hai lớp 0,5; nhận diện lừa đảo 0,5; sao lưu 0,5."})),
        practicalItems:[0,1,2,5].map(i=>({machine_id:students[i].machine_id,student_id:students[i].student_id,name:students[i].name,status:"deleted",auto_milli:3500,manual_milli:i===5?null:4000,final_milli:4000,pending:i===5,message:"[Demo] Đã thu đủ 2 file mẫu và kiểm chứng.",warning:"",inconclusive_checks:0,missing:[],files:[{relative_path:"BaiLam.docx",size:24576,sha256:"demo-sha256-du-lieu-gia"},{relative_path:"BangDiem.xlsx",size:18432,sha256:"demo-sha256-du-lieu-gia"}],checks:[{label:"Có tiêu đề BÀI LÀM",status:"passed",status_label:"Đạt",points_milli:1000,max_milli:1000,detail:"Dữ liệu mẫu"},{label:"Ô D2 dùng SUM",status:i===5?"inconclusive":"passed",status_label:i===5?"Không kết luận được":"Đạt",points_milli:i===5?0:1000,max_milli:1000,detail:"Dữ liệu mẫu"}],criteria:[{id:"c1",label:"Hoàn thành file Word",max_milli:2500,auto_milli:2000,points_milli:i===5?2000:2000,comment:"Mẫu"},{id:"c2",label:"Hoàn thành bảng tính Excel",max_milli:2500,auto_milli:1500,points_milli:i===5?null:2000,comment:""}]})),
        practicalStarterFiles:[], practicalFolder:"ThiThucHanh_Demo_7A9", images:[],
        violations:[{id:"demo-v1",machine_id:"MAY05",student_id:"HS05",name:students[4].name,time_text:"08:12",label:"Mất tập trung khỏi cửa sổ thi",severity:2,detail:"Ứng dụng mẫu mở 20 giây",active_app:"Chrome mẫu",window_title:"Trang học tập mẫu",status:"new",teacher_note:""},{id:"demo-v2",machine_id:"MAY03",student_id:"HS03",name:students[2].name,time_text:"08:05",label:"Chuyển ứng dụng được phép",severity:1,detail:"Word mẫu",active_app:"Word",window_title:"BaiLam.docx",status:"reviewed",teacher_note:"Đã nhắc mẫu"}],
        sessionQuestions:[{id:"q1",kind:"mcq",text:"Thiết bị nào là bộ nhớ trong?",correct:["A"],correct_text:"A"},{id:"q2",kind:"true_false",text:"Xác định đúng/sai về an toàn mạng.",correct:["1","0","1","0"],correct_text:"D,S,D,S"},{id:"q8",kind:"essay",text:"Bảo vệ tài khoản và dữ liệu cá nhân.",correct:["Hướng dẫn chấm mẫu"],correct_text:"Hướng dẫn chấm mẫu"}],
        keyHistory:[{time_text:"08:40",qid:"q1",old_correct:["B"],new_correct:["A"],changed_students:3,reason:"Sửa đáp án mẫu để xem lịch sử phúc khảo"}],
        stats:{students_counted:10,questions:[{index:1,kind:"mcq",text:"Thiết bị nào là bộ nhớ trong?",difficulty:"Trung bình",avg_pct:80,full:8,partial:0,wrong:2,blank:0,pending:0,distribution:[{label:"A",count:8,is_correct:true},{label:"B",count:2,is_correct:false}],distractors:[],top_wrong_fill:[]},{index:2,kind:"true_false",text:"An toàn mạng",difficulty:"Khó",avg_pct:55,full:3,partial:5,wrong:2,blank:0,pending:0,distribution:[{label:"Đúng hết",count:3,is_correct:true}],distractors:["Ý 3 sai nhiều (mẫu)"],top_wrong_fill:[]}]},
        bankFilterIds:null,bankPackageB64:"",gradingFileB64:"",bankPackageName:"",bankPreview:null,transferSelections:{},lobbySelections:{},drafts:{},editingExamId:"demo-de-1",
        sessions:[{id:"demo-ca-7a9",class_name:"7A9 mẫu",title:"Kiểm tra mẫu Tin học 7 (Demo)",state:"finished",submitted:10,roster_count:12,absent:1,exempt:1,pending_essay:1,active:true},{id:"demo-ca-cho",class_name:"8A12 mẫu",title:"Ca chờ mẫu (Demo)",state:"waiting",submitted:0,roster_count:10,absent:0,exempt:0,pending_essay:0,active:false}],
        activeTab:examState.activeTab || "questions" };
    }
    function renderDemoExamLists() {
      const sel=document.getElementById("exam-select");
      if(sel){ sel.innerHTML=examState.exams.map(e=>`<option value="${escapeHtml(e.id)}">${escapeHtml(e.title)} — ${escapeHtml(e.subject)} ${escapeHtml(e.grade)} · ${escapeHtml(e.level)} · #${e.tags.map(escapeHtml).join(" #")} · ${e.question_count} câu (${e.essay_count} tự luận) · 10 điểm · đã dùng ${e.uses} ca</option>`).join(""); sel.value=examState.editingExamId || "demo-de-1"; }
      const ss=document.getElementById("exam-session-select");
      if(ss){ ss.innerHTML=examState.sessions.map(x=>`<option value="${escapeHtml(x.id)}"${x.active?" selected":""}>${escapeHtml(x.class_name)} · ${escapeHtml(x.title)} · ${x.state==="finished"?"Đã thu/chờ chấm hoặc hoàn tất":"Chờ mở/phòng chờ"} · ${x.submitted}/${x.roster_count} nộp${x.absent?` · ${x.absent} vắng`:""}${x.exempt?` · ${x.exempt} miễn thi`:""}${x.pending_essay?` · chờ chấm ${x.pending_essay}`:""}${x.active?" · đang chọn":""}</option>`).join(""); }
      examBankFillFilter("exam-bank-filter-subject",["Tin học"],"Tất cả môn");
      examBankFillFilter("exam-bank-filter-grade",["7","8"],"Tất cả khối");
      examBankFillFilter("exam-bank-filter-level",["Thông hiểu","Vận dụng","Hỗn hợp"],"Tất cả mức độ");
      examBankFillFilter("exam-bank-filter-tag",["mẫu","giữa kì","mạng","thực hành"],"Tất cả nhãn");
      examBankSelectedChanged();
    }
    function renderDemoExamAll() {
      renderDemoExamLists(); renderExamRoster(); renderExamSession(); renderExamViolations(); renderExamEssay(); renderExamPractical(); renderExamCorrect(); renderExamStats(); renderExamSummary();
      const preview=document.getElementById("exam-preview");
      if(preview) preview.innerHTML=`<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>[Demo] Đề mẫu hợp lệ: 8 câu.</strong> Phần I trắc nghiệm 6 điểm, Phần II tự luận/thực hành 4 điểm; đáp án mẫu hiện ở tab Tổng hợp.</div>`;
      const matches=document.getElementById("exam-bank-matches");
      if(matches) matches.innerHTML=`<div class="panel-note" style="margin-top:0">[Demo] Khớp ${examState.exams.length}/${examState.exams.length} bộ đề mẫu. Bấm Tìm/Lọc hoặc Bỏ lọc chỉ mô phỏng trên ngân hàng mẫu.</div>`;
      const imp=document.getElementById("exam-bank-import-preview");
      if(imp) imp.innerHTML=`<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>[Demo] Gói mẫu hợp lệ:</strong> chia sẻ bộ đề (.qlpmde) · có mật khẩu mẫu · 1 bộ đề mẫu, kèm đáp án. Không đọc gói thật trong Demo.</div>`;
      const ready=document.getElementById("exam-readiness");
      if(ready) ready.innerHTML=`<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>[Demo] Sẵn sàng mẫu:</strong> 10/10 máy mẫu trực tuyến, đủ phiên bản, nhận đề/ảnh, khóa và danh tính; 1 vắng, 1 miễn thi giữ dòng.</div>`;
      const grading=document.getElementById("exam-grading-preview");
      if(grading) grading.innerHTML=`<div class="panel-note" style="margin-top:0">[Demo] Đối chiếu phiếu chấm mẫu: 2 mục đặt điểm, 0 mục xóa điểm, 1 mục để trống giữ nguyên. Chọn phiếu thật trong Demo bị chặn để không tải điểm thật lên máy chủ.</div>`;
      const hist=document.getElementById("exam-bank-history");
      if(hist) hist.innerHTML=`<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.5rem .65rem"><strong>[Demo] Kiểm tra mẫu Tin học 7</strong> · đã dùng 2 ca mẫu · 20 lượt học sinh mẫu · 1 cảnh báo cần xem<div class="panel-note">Ca lớp 7A9 mẫu · 10/12 học sinh đã vào bài · trạng thái finished</div><table style="width:100%;border-collapse:collapse;font-size:.78rem"><tbody><tr><td style="padding:.25rem .4rem"><strong>Câu 1</strong> · Trắc nghiệm</td><td>10 bài · 2 ca</td><td>80%</td><td>Đúng 8 · Sai 2</td><td>A: 8 ✓ · B: 2</td></tr></tbody></table></div>`;
    }
    function activateDemoExam() {
      if (examState.demoSample) { renderDemoExamAll(); return; }
      examLiveStash = { state: examState, dom: examSnapshotDom(), guardSessions: examGuardSessions, guardActive: examGuardActiveSession };
      examState = demoExamState();
      examGuardSessions = []; examGuardActiveSession = null;
      const set=(id,v)=>{const el=document.getElementById(id); if(el) el.value=v;};
      const check=(id,v)=>{const el=document.getElementById(id); if(el) el.checked=!!v;};
      set("exam-title","Kiểm tra mẫu Tin học 7 (Demo)"); set("exam-subject","Tin học"); set("exam-grade","7"); set("exam-level","Hỗn hợp"); set("exam-tags","mẫu, giữa kì");
      set("exam-text","[PHAN|diem=6] Phần I. Trắc nghiệm\n[MCQ] Câu 1: Thiết bị nào là bộ nhớ trong?\n*A. RAM  B. Ổ cứng  C. Màn hình  D. Máy in\n\n[DS] Câu 2: Xác định đúng/sai về an toàn mạng.\n*Ý 1: Không chia sẻ mật khẩu.\nÝ 2: Bấm mọi liên kết lạ.\n\n[PHAN|diem=4] Phần II. Tự luận\n[TL] Câu 8: Trình bày cách bảo vệ tài khoản và dữ liệu cá nhân.");
      set("exam-bank-password",""); set("exam-bank-import-password",""); check("exam-bank-include-answers",true);
      set("exam-class","7A9 mẫu"); set("exam-duration","30"); check("exam-show-score",false); check("exam-lock-internet",true);
      set("exam-roster-text",examState.roster.map(s=>`${s.student_id}, ${s.name}`).join("\n"));
      check("exam-practical-enabled",true); const pc=document.getElementById("exam-practical-config"); if(pc) pc.classList.remove("hidden");
      set("exam-practical-theory-points","5"); set("exam-practical-points","5"); set("exam-practical-autosave","60");
      set("exam-practical-instructions","Mở file dữ liệu mẫu, hoàn thành BaiLam.docx và BangDiem.xlsx trong thư mục ca thi mẫu rồi nộp bài.");
      set("exam-practical-required","BaiLam.docx\nBangDiem.xlsx");
      set("exam-practical-criteria","Hoàn thành file Word | 2.5\nHoàn thành bảng tính Excel | 2.5");
      set("exam-practical-checks","1 | doc_heading_contains | BaiLam.docx | | | BÀI LÀM | 1 | Có tiêu đề BÀI LÀM\n2 | cell_formula_contains | BangDiem.xlsx | Diem | D2 | SUM | 1 | Ô D2 dùng SUM");
      check("exam-practical-lock-internet",true); check("exam-practical-lock-usb",true); check("exam-practical-block-apps",true);
      const starter=document.getElementById("exam-practical-starter-list"); if(starter) starter.textContent="[Demo] File dữ liệu mẫu: DuLieuMau.docx, BangDiemMau.xlsx (dữ liệu giả).";
      ["exam-file","exam-bank-import-file","exam-roster-file","exam-practical-starter","exam-grading-file"].forEach(id=>{const el=document.getElementById(id); if(el) el.value="";});
      renderDemoExamAll();
      if (typeof renderExamGuardStrip === "function") renderExamGuardStrip();
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
      examDemoStatus("Đang xem ca kiểm tra mẫu đủ 5 tab: đề/ngân hàng, danh sách lớp, tổ chức/thu bài, chấm tự luận/thực hành, phổ điểm/phúc khảo");
    }
    function restoreLiveExam() {
      if (!examState.demoSample && !examLiveStash) return;
      if (examLiveStash) {
        examState = examLiveStash.state;
        examGuardSessions = examLiveStash.guardSessions || [];
        examGuardActiveSession = examLiveStash.guardActive || null;
        examRestoreDom(examLiveStash.dom);
        examLiveStash = null;
      } else {
        examState = { exams: [], roster: [], session: null, essayItems: [], practicalItems: [], practicalStarterFiles: [], practicalFolder: "", images: [], violations: [], sessionQuestions: [], keyHistory: [], stats: null, bankFilterIds: null, bankPackageB64: "", gradingFileB64: "", bankPackageName: "", bankPreview: null, transferSelections: {}, lobbySelections: {}, drafts: {}, editingExamId: "", sessions: [], activeTab: examState.activeTab || "questions" };
      }
      renderExamRoster(); renderExamSession(); renderExamViolations(); renderExamEssay(); renderExamPractical(); renderExamCorrect(); renderExamStats(); renderExamSummary();
      if (typeof renderExamGuardStrip === "function") renderExamGuardStrip();
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
    }

    async function toggleExamPanel(ev) {
      // Nút Kiểm tra nằm ngoài panel: không chặn lan truyền thì trình
      // xử lý nhấp chuột toàn cục (11-boot.js) đóng panel ngay trong
      // cùng cú nhấp vừa mở — nút trông như chết (thầy báo 31/12/2026).
      if (ev && typeof ev.stopPropagation === "function") ev.stopPropagation();
      const panel = document.getElementById("exam-panel");
      if (!panel) return;
      if (examPanelIsOpen()) {
        panel.classList.add("hidden");
        if (examPollTimer) { clearInterval(examPollTimer); examPollTimer = null; }
        return;
      }
      closeAllPopups("exam-panel");
      panel.classList.remove("hidden");
      if (examIsDemo()) {
        activateDemoExam();
        examSwitchTab(examState.activeTab || "questions");
        return;
      }
      restoreLiveExam();
      examSwitchTab(examState.activeTab || "questions");
      renderExamRoster();
      await loadExamList();
      await examBankRefreshFilters();
      await loadExamStatus(); await loadExamSessions();
      if (examState.session) { await loadExamEssay(); await loadExamPractical(); }
      if (examPollTimer) clearInterval(examPollTimer);
      examPollTimer = setInterval(() => {
        if (!examPanelIsOpen()) { clearInterval(examPollTimer); examPollTimer = null; return; }
        loadExamStatus(true);
      }, 2500);
    }

    // ---------- Bộ đề ----------
    async function loadExamList(selectId = "") {
      if (examIsDemo()) { activateDemoExam(); if(selectId) examState.editingExamId=selectId; renderDemoExamLists(); examDemoStatus("Đã làm mới danh sách bộ đề mẫu"); return; }
      try {
        const data = await examApi("/api/exam/list");
        examState.exams = Array.isArray(data.exams) ? data.exams : [];
        const sel = document.getElementById("exam-select");
        if (sel) {
          const current = selectId || sel.value;
          const visible = examState.bankFilterIds
            ? examState.exams.filter(e => examState.bankFilterIds.includes(e.id))
            : examState.exams;
          sel.innerHTML = visible.length
            ? visible.map(e =>
                `<option value="${escapeHtml(e.id)}">${escapeHtml(e.title || "(chưa đặt tên)")} — ${escapeHtml(e.subject || "")} ${escapeHtml(e.grade || "")}${e.level ? ` · ${escapeHtml(e.level)}` : ""}${(e.tags || []).length ? ` · #${e.tags.map(t => escapeHtml(t)).join(" #")}` : ""} · ${e.question_count} câu${e.essay_count ? ` (${e.essay_count} tự luận)` : ""} · ${((e.total_milli || 0) / 1000)} điểm${e.uses ? ` · đã dùng ${e.uses} ca` : ""}${e.missing_answers ? ` · ⚠ thiếu đáp án ${e.missing_answers} câu` : ""}</option>`).join("")
            : (examState.exams.length
                ? `<option value="">Không có bộ đề nào khớp điều kiện lọc — bấm Bỏ lọc ở phần Ngân hàng đề</option>`
                : `<option value="">Chưa có bộ đề nào — nhập đề ở đầu tab này rồi bấm Lưu bộ đề mới</option>`);
          if (current && visible.some(e => e.id === current)) sel.value = current;
          examBankSelectedChanged();
        }
      } catch (err) {
        examSetStatus(`Không tải được danh sách bộ đề: ${err.message}`, true);
      }
    }

    function examFormValues() {
      const text = document.getElementById("exam-text").value;
      return {
        title: document.getElementById("exam-title").value.trim(),
        subject: document.getElementById("exam-subject").value.trim(),
        grade: document.getElementById("exam-grade").value.trim(),
        level: (document.getElementById("exam-level") || {}).value || "",
        tags: ((document.getElementById("exam-tags") || {}).value || "").split(",").map(t => t.trim()).filter(Boolean),
        text,
        images: examCurrentImages(text),
      };
    }

    async function examPreview() {
      if (examIsDemo()) { activateDemoExam(); const box=document.getElementById("exam-preview"); if(box) box.innerHTML=`<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>[Demo] Đề mẫu hợp lệ: 8 câu.</strong> Đáp án mẫu: Câu 1 A; Câu 2 D,S,D,S; tự luận ở cuối.</div>`; examDemoStatus("Xem trước đề mẫu đạt"); return; }
      const box = document.getElementById("exam-preview");
      try {
        const data = await examApi("/api/exam/preview", examFormValues(), true);
        const errors = Array.isArray(data.errors) ? data.errors : [];
        const questions = Array.isArray(data.questions) ? data.questions : [];
        let html = "";
        if (errors.length) {
          html += `<div style="border:1px solid #fca5a5;background:#fef2f2;border-radius:.7rem;padding:.5rem .65rem;color:#991b1b">` +
            `<strong>Đề còn ${errors.length} lỗi, sửa rồi xem trước lại:</strong><ul style="margin:.3rem 0 0 1.1rem">` +
            errors.map(e => `<li>${escapeHtml(e)}</li>`).join("") + `</ul></div>`;
        } else {
          html += `<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>Đề hợp lệ: ${questions.length} câu.</strong> Kiểm tra đáp án bên dưới rồi bấm Lưu bộ đề.</div>`;
        }
        const groups = Array.isArray(data.groups) ? data.groups : [];
        const images = Array.isArray(data.images) ? data.images : examCurrentImages(examFormValues().text);
        let lastGroup = ""; let lastSection = "";
        const sections = Array.isArray(data.sections) ? data.sections : [];
        html += questions.map((q, idx) => {
          const correct = Array.isArray(q.correct) ? q.correct : [];
          let detail = "";
          if (q.kind === "matching") {
            const right = Array.isArray(q.right_options) ? q.right_options : [];
            detail = (q.options || []).map((opt, oi) => {
              const target = right.find(r => r.id === correct[oi]);
              return `<div style="font-weight:700;color:#14532d">${escapeHtml(opt.id)}. ${examRichText(opt.text, images)} → ${target ? examRichText(target.text, images) : escapeHtml(correct[oi] || "")} ✓</div>`;
            }).join("") +
              `<div class="panel-note" style="margin-top:0">Cột phải học sinh thấy bị đảo thứ tự: ${right.map(r => escapeHtml(r.text)).join(" · ")}</div>`;
          } else if (Array.isArray(q.options) && q.options.length) {
            detail = q.options.map((opt, oi) => {
              const isCorrect = q.kind === "true_false"
                ? String(correct[oi] ?? "") === "1"
                : correct.includes(opt.id);
              return `<div style="${isCorrect ? "font-weight:800;color:#14532d" : ""}">${escapeHtml(opt.id)}. ${examRichText(opt.text, images)}${isCorrect ? " ✓ đáp án" : ""}</div>`;
            }).join("");
          } else if (q.kind === "fill") {
            detail = `<div>Đáp án chấp nhận: ${correct.map(c => `<strong>${escapeHtml(c)}</strong>`).join(" · ")}</div>`;
          } else if (q.kind === "essay" && correct.length) {
            detail = `<div class="panel-note" style="margin-top:0">Gợi ý chấm: ${escapeHtml(correct[0])}</div>`;
          }
          let groupHtml = "";
          if (q.group_id && q.group_id !== lastGroup) {
            lastGroup = q.group_id;
            const group = groups.find(g => g.id === q.group_id);
            if (group) {
              groupHtml = `<div style="border:1px solid #e8c96a;background:#fff8e6;border-radius:.7rem;padding:.45rem .6rem;margin-top:.35rem"><strong>Đoạn văn / dữ kiện dùng chung</strong><br>${examRichText(group.text, images)}</div>`;
            }
          }
          let sectionHtml = "";
          if (q.section_id && q.section_id !== lastSection) { lastSection=q.section_id; const sec=sections.find(x=>x.id===q.section_id); if(sec) sectionHtml=`<div style="font-weight:800;margin-top:.5rem">${escapeHtml(sec.title)} — ${sec.points_milli/1000} điểm</div>`; }
          return sectionHtml + groupHtml + `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.45rem .6rem;margin-top:.35rem">` +
            `<strong>Câu ${idx + 1}</strong> · ${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)} · ${q.points} điểm<br>${examRichText(q.text, images)}${detail}</div>`;
        }).join("");
        if (data.needs_v2) {
          html += `<div class="panel-note">Đề dùng tính năng đợt 2 (nhiều đáp án/ghép nối/nhóm/ảnh): máy học sinh cần bản v1.5.0.</div>`;
        }
        if (box) box.innerHTML = html;
        examSetStatus(errors.length ? "Đề còn lỗi, chưa lưu được." : `Xem trước đạt: ${questions.length} câu.`, !!errors.length);
      } catch (err) {
        examSetStatus(`Không xem trước được đề: ${err.message}`, true);
      }
    }

    async function examDownloadTemplate() {
      if (examIsDemo()) { examDemoStatus("Không tải Word mẫu thật trong Demo; bố cục nút giữ như thật"); return; }
      try {
        const res=await fetch(`${API_BASE}/api/exam/template.docx`,{cache:"no-store",headers:authHeaders()});
        if(!res.ok) throw new Error(`HTTP ${res.status}`);
        const blob=await res.blob(); const url=URL.createObjectURL(blob); const a=document.createElement("a");
        a.href=url; a.download="Mau-de-kiem-tra-QLPM-AI.docx"; document.body.appendChild(a); a.click(); a.remove();
        setTimeout(()=>URL.revokeObjectURL(url),4000);
        examSetStatus("Đã tải file Word mẫu chuẩn. Thầy sửa nội dung trong Word rồi nhập lại ở ô File đề.");
      } catch(err){ examSetStatus(`Không tải được Word mẫu: ${err.message}`,true); }
    }
    async function examSave(update=false) {
      if (examIsDemo()) { activateDemoExam(); examDemoStatus(update?"Đã mô phỏng cập nhật bộ đề mẫu, giữ nguyên mã đề mẫu":"Đã mô phỏng lưu bộ đề mẫu mới"); renderDemoExamLists(); return; }
      const values = examFormValues();
      if (!values.title) { examSetStatus("Thầy nhập tên bài kiểm tra trước khi lưu bộ đề.", true); return; }
      if (!values.text.trim()) { examSetStatus("Nội dung đề đang trống.", true); return; }
      try {
        const payload = update ? {...values,id:examState.editingExamId || (document.getElementById("exam-select")||{}).value || ""} : values;
        if(update && !payload.id){examSetStatus("Chưa chọn bộ đề đang sửa để cập nhật.",true);return;}
        const data = await examApi("/api/exam/save", payload);
        examState.editingExamId=data.id||payload.id||"";
        examSetStatus(update ? "Đã cập nhật đúng bộ đề đang sửa, không tạo bản trùng." : "Đã lưu bộ đề mới. Thầy chọn đề ở phần Bộ đề đã lưu rồi sang tab Ca thi nhập danh sách lớp.");
        addLog("info", ` ${update?"Đã cập nhật":"Đã lưu"} bộ đề kiểm tra “${values.title}”`);
        await loadExamList(data.id || "");
      } catch (err) {
        examSetStatus(`Không lưu được bộ đề: ${err.message}`, true);
      }
    }

    async function examDeleteSelected() {
      if (examIsDemo()) { const ok=await showConfirmModal({title:"Xóa bộ đề mẫu",message:"Xóa bộ đề mẫu đang chọn khỏi ngân hàng mẫu?",confirmText:"Xóa bộ đề",danger:true}); if(ok) examDemoStatus("Đã mô phỏng xóa bộ đề mẫu"); return; }
      const sel = document.getElementById("exam-select");
      const exam = examState.exams.find(e => e.id === (sel && sel.value));
      if (!exam) { examSetStatus("Chưa chọn bộ đề để xóa.", true); return; }
      const ok = await showConfirmModal({
        title: "Xóa bộ đề",
        message: `Xóa bộ đề “${exam.title}” khỏi máy giáo viên? Ca kiểm tra đang chạy (nếu có) dùng bản chụp riêng nên không bị ảnh hưởng.`,
        confirmText: "Xóa bộ đề",
        cancelText: "Hủy",
        danger: true,
      });
      if (!ok) return;
      try {
        await examApi("/api/exam/delete", { id: exam.id });
        examSetStatus(`Đã xóa bộ đề “${exam.title}”.`);
        await loadExamList();
      } catch (err) {
        examSetStatus(`Không xóa được bộ đề: ${err.message}`, true);
      }
    }

    // ---------- Đọc file .docx/.xlsx (zip) ngay trong giao diện ----------
    // Đọc central directory của zip, giải nén stored/deflate-raw bằng
    // DecompressionStream có sẵn của trình duyệt/WebView2 — không thư viện.
    async function examUnzip(buffer) {
      const view = new DataView(buffer);
      const bytes = new Uint8Array(buffer);
      let eocd = -1;
      for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 22 - 65536); i--) {
        if (view.getUint32(i, true) === 0x06054b50) { eocd = i; break; }
      }
      if (eocd < 0) throw new Error("File không phải định dạng zip/docx/xlsx hợp lệ.");
      const count = view.getUint16(eocd + 10, true);
      // Chống zip-bomb: giới hạn số mục và tổng dung lượng giải nén
      // khai trong central directory TRƯỚC khi giải nén bất cứ mục nào.
      if (count > 512) throw new Error("File có quá nhiều mục bên trong, không phải docx/xlsx hợp lệ.");
      let offset = view.getUint32(eocd + 16, true);
      let totalUncompressed = 0;
      const decoder = new TextDecoder("utf-8");
      const entries = new Map();
      for (let n = 0; n < count; n++) {
        if (view.getUint32(offset, true) !== 0x02014b50) break;
        if (offset + 46 > bytes.length) throw new Error("File zip bị hỏng (central directory vượt quá file).");
        const method = view.getUint16(offset + 10, true);
        const compSize = view.getUint32(offset + 20, true);
        const uncompSize = view.getUint32(offset + 24, true);
        totalUncompressed += uncompSize;
        if (uncompSize > 16 * 1024 * 1024 || totalUncompressed > 32 * 1024 * 1024) {
          throw new Error("File giải nén quá lớn (nghi zip-bomb). Thầy kiểm tra lại file Word/Excel gốc.");
        }
        if (compSize > 0 && uncompSize / compSize > 200 && uncompSize > 1024 * 1024) {
          throw new Error("File nén bất thường (tỉ lệ giải nén quá cao), đã từ chối để bảo vệ máy.");
        }
        const nameLen = view.getUint16(offset + 28, true);
        const extraLen = view.getUint16(offset + 30, true);
        const commentLen = view.getUint16(offset + 32, true);
        const localOffset = view.getUint32(offset + 42, true);
        const name = decoder.decode(bytes.subarray(offset + 46, offset + 46 + nameLen));
        if (localOffset + 30 > bytes.length) throw new Error("File zip bị hỏng (mục vượt quá file).");
        const localNameLen = view.getUint16(localOffset + 26, true);
        const localExtraLen = view.getUint16(localOffset + 28, true);
        const dataStart = localOffset + 30 + localNameLen + localExtraLen;
        const compressed = bytes.subarray(dataStart, dataStart + compSize);
        let data;
        if (method === 0) {
          data = compressed.slice();
        } else if (method === 8) {
          if (typeof DecompressionStream === "undefined") {
            throw new Error("Trình duyệt này chưa hỗ trợ giải nén docx/xlsx. Thầy lưu đề thành .txt hoặc dán nội dung vào ô văn bản.");
          }
          const stream = new Blob([compressed]).stream()
            .pipeThrough(new DecompressionStream("deflate-raw"));
          data = new Uint8Array(await new Response(stream).arrayBuffer());
          if (data.length > 16 * 1024 * 1024) throw new Error("Một mục trong file giải nén quá lớn, đã từ chối.");
        } else {
          throw new Error(`File dùng cách nén zip chưa hỗ trợ (method ${method}).`);
        }
        entries.set(name, data);
        offset += 46 + nameLen + extraLen + commentLen;
      }
      return entries;
    }

    function examXmlText(entries, name) {
      const data = entries.get(name);
      if (!data) return null;
      return new TextDecoder("utf-8").decode(data);
    }

    // Node có nằm trong một thẻ tổ tiên (kể cả chính nó) với localName
    // cho trước không. Hộp văn bản Word thường có hai bản: mc:Choice
    // (w:drawing/w:txbxContent) và mc:Fallback (w:pict/v:textbox) chứa
    // cùng chữ/ảnh — chỉ đọc bản Choice, bỏ Fallback để không trùng đôi.
    function examNodeIn(node, localName) {
      for (let n = node; n; n = n.parentNode) {
        if (n.localName === localName) return true;
      }
      return false;
    }
    // Như examNodeIn nhưng chỉ tính tổ tiên nằm giữa node và boundary
    // (không tính chính boundary hay tổ tiên phía trên boundary).
    function examNodeInWithin(node, localName, boundary) {
      for (let n = node.parentNode; n && n !== boundary; n = n.parentNode) {
        if (n.localName === localName) return true;
      }
      return false;
    }
    function examAttrByLocalName(node, localName) {
      for (const attr of node.attributes || []) {
        if (attr.localName === localName || attr.name.endsWith(":" + localName)) return attr.value;
      }
      return "";
    }
    function examParagraphInfo(p, embedMap) {
      // Đọc theo từng run để nhận biết gạch chân (đáp án đúng trong
      // nhiều đề Word) thay vì mất dấu khi chỉ lấy text thuần. Run trong
      // hộp văn bản (txbxContent) vẫn được đọc; bản Fallback bị bỏ.
      const map = embedMap || examState.docxEmbedMap || {};
      let text = "";
      let underlined = false;
      const runs = [];
      for (const node of p.getElementsByTagName("*")) {
        // Chỉ run cấp đoạn văn này: run trong hộp văn bản lồng bên trong
        // đã được đọc qua run ngoài chứa hộp, đọc riêng sẽ trùng đôi.
        if (node.localName === "r" && !examNodeIn(node, "Fallback")
          && !examNodeInWithin(node, "txbxContent", p)) runs.push(node);
      }
      const readNode = (node) => {
        let out = "";
        for (const n of node.getElementsByTagName("*")) {
          if (examNodeIn(n, "Fallback")) continue;
          if (n.localName === "t") out += n.textContent;
          else if (n.localName === "tab") out += "\t";
          else if (n.localName === "br" || n.localName === "cr") out += "\n";
          else if (n.localName === "blip" || n.localName === "imagedata") {
            // a:blip r:embed (DrawingML) hoặc v:imagedata r:id (VML,
            // hộp văn bản/hình cũ) — cả hai trỏ quan hệ ảnh của phần
            // đang đọc (document/header/footer có quan hệ riêng).
            const embed = examAttrByLocalName(n, "embed") || examAttrByLocalName(n, "id");
            const imageId = embed ? map[embed] : "";
            if (imageId) out += ` [[IMG:${imageId}]] `;
          }
        }
        return out;
      };
      if (runs.length) {
        for (const run of runs) {
          const runText = readNode(run);
          if (!runText.trim()) { text += runText; continue; }
          let runUnderlined = false;
          for (const n of run.getElementsByTagName("*")) {
            if (n.localName === "u" && !examNodeIn(n, "Fallback")) {
              const val = n.getAttribute("w:val") || n.getAttribute("val") || "";
              if (val !== "none") runUnderlined = true;
            }
          }
          if (runUnderlined) underlined = true;
          text += runText;
        }
      } else {
        text = readNode(p);
      }
      return { text: text.trim(), underlined };
    }
    function examParagraphText(p, embedMap) { return examParagraphInfo(p, embedMap).text; }

    // Số tự động của Word (numbering.xml): đoạn văn đánh số "Câu 1"
    // hoặc phương án a/b/c không chứa chữ số trong text; phải tự sinh
    // tiền tố theo bộ đếm, nếu không nhập đề mất số câu/phương án.
    function examDocxNumbering(entries) {
      const xml = examXmlText(entries, "word/numbering.xml");
      const abstracts = {};
      const nums = {};
      if (!xml) return { prefix: () => "" };
      const doc = new DOMParser().parseFromString(xml, "application/xml");
      const attr = (el, name) => el.getAttribute("w:" + name) || el.getAttribute(name) || "";
      for (const abs of doc.getElementsByTagName("*")) {
        if (abs.localName !== "abstractNum") continue;
        const levels = {};
        for (const lvl of abs.children) {
          if (lvl.localName !== "lvl") continue;
          const ilvl = parseInt(attr(lvl, "ilvl"), 10) || 0;
          const find = (name) => {
            for (const n of lvl.getElementsByTagName("*")) if (n.localName === name) return attr(n, "val");
            return "";
          };
          levels[ilvl] = {
            fmt: find("numFmt") || "decimal",
            text: find("lvlText"),
            start: parseInt(find("start"), 10) || 1,
          };
        }
        abstracts[attr(abs, "abstractNumId")] = levels;
      }
      for (const num of doc.getElementsByTagName("*")) {
        if (num.localName !== "num") continue;
        let abstractId = "";
        for (const n of num.getElementsByTagName("*")) {
          if (n.localName === "abstractNumId") abstractId = attr(n, "val");
        }
        nums[attr(num, "numId")] = abstractId;
      }
      const counters = {};
      const formatCount = (fmt, n) => {
        if (fmt === "lowerLetter") return String.fromCharCode(96 + ((n - 1) % 26) + 1);
        if (fmt === "upperLetter") return String.fromCharCode(64 + ((n - 1) % 26) + 1);
        if (fmt === "lowerRoman" || fmt === "upperRoman") {
          const table = [[10, "x"], [9, "ix"], [5, "v"], [4, "iv"], [1, "i"]];
          let out = "", v = n;
          for (const [value, glyph] of table) while (v >= value) { out += glyph; v -= value; }
          return fmt === "upperRoman" ? out.toUpperCase() : out;
        }
        return String(n);
      };
      return {
        prefix(p) {
          let numId = "", ilvl = 0, hasNum = false;
          for (const n of p.getElementsByTagName("*")) {
            if (n.localName === "numPr") hasNum = true;
            else if (n.localName === "numId") numId = attr(n, "val");
            else if (n.localName === "ilvl") ilvl = parseInt(attr(n, "val"), 10) || 0;
          }
          if (!hasNum || !numId || numId === "0") return "";
          const levels = abstracts[nums[numId]];
          const level = levels && levels[ilvl];
          if (!level || level.fmt === "bullet" || level.fmt === "none") return "";
          counters[numId] = counters[numId] || {};
          const current = counters[numId][ilvl] === undefined
            ? level.start : counters[numId][ilvl] + 1;
          counters[numId][ilvl] = current;
          for (const key of Object.keys(counters[numId])) {
            if (parseInt(key, 10) > ilvl) delete counters[numId][key];
          }
          if (level.text) {
            return level.text.replace(/%(\d+)/g, (m, d) => {
              const lv = parseInt(d, 10) - 1;
              const fmt = (levels[lv] || level).fmt;
              const value = counters[numId][lv] === undefined ? (levels[lv] || level).start : counters[numId][lv];
              return formatCount(fmt, value);
            }) + " ";
          }
          return formatCount(level.fmt, current) + ". ";
        },
      };
    }

    function examBytesToBase64(bytes) {
      let binary = "";
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
      }
      return btoa(binary);
    }

    function examImageMime(bytes) {
      if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) return "image/png";
      if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
      if (bytes.length >= 6 && String.fromCharCode.apply(null, bytes.subarray(0, 6)).startsWith("GIF8")) return "image/gif";
      if (bytes.length >= 12 && String.fromCharCode.apply(null, bytes.subarray(0, 4)) === "RIFF"
        && String.fromCharCode.apply(null, bytes.subarray(8, 12)) === "WEBP") return "image/webp";
      return "";
    }

    // Trích ảnh word/media/* của .docx theo quan hệ r:embed/r:id của
    // TỪNG phần: nội dung chính (document.xml) và đầu trang/chân trang
    // (header*.xml/footer*.xml). Mỗi phần có file quan hệ riêng
    // (word/_rels/<phần>.rels) và cùng một mã rId ở hai phần có thể trỏ
    // hai ảnh khác nhau, nên bản đồ embed phải tách theo phần. Ảnh trong
    // hộp văn bản nằm ngay trong phần chứa nó (blip/imagedata) nên được
    // trích như ảnh thường; bản Fallback trùng bị bỏ qua khi quét.
    // Giới hạn an toàn khớp máy chủ: 20 ảnh, 512 KB/ảnh, tổng 1 MB; ảnh
    // vượt giới hạn/sai định dạng/thiếu file/liên kết ngoài bị bỏ và báo
    // rõ vị trí + tên file, không bỏ lặng.
    function examDocxPartLabel(part) {
      if (/^word\/header\d*\.xml$/.test(part)) return "đầu trang";
      if (/^word\/footer\d*\.xml$/.test(part)) return "chân trang";
      return "nội dung chính";
    }
    function examDocxExtractImages(entries) {
      const parts = ["word/document.xml"];
      // Đầu trang trước chân trang cho thứ tự mốc/cảnh báo dễ đoán.
      for (const kind of ["header", "footer"]) {
        for (const name of [...entries.keys()].sort()) {
          if (new RegExp(`^word/${kind}\\d*\\.xml$`).test(name)) parts.push(name);
        }
      }
      const images = [];
      const embedMaps = {};
      const skipped = [];
      const warnings = [];
      // Ảnh đầu/chân trang không có vị trí trong dòng đề: mốc của chúng
      // được đặt ở đầu/cuối văn bản để thầy chuyển vào đúng câu hoặc xóa
      // (logo), kèm cảnh báo rõ — không tự gắn vào câu nào.
      const extraMarkers = [];
      let total = 0;
      const targetToImageId = {};
      for (const part of parts) {
        const partXml = examXmlText(entries, part);
        embedMaps[part] = {};
        if (!partXml) continue;
        const label = examDocxPartLabel(part);
        // Quan hệ của riêng phần này.
        const embedToTarget = {};
        const relsXml = examXmlText(entries, `word/_rels/${part.split("/").pop()}.rels`);
        if (relsXml) {
          const relsDoc = new DOMParser().parseFromString(relsXml, "application/xml");
          for (const rel of relsDoc.getElementsByTagName("*")) {
            if (rel.localName !== "Relationship") continue;
            const id = rel.getAttribute("Id");
            const target = rel.getAttribute("Target") || "";
            if (id && target) {
              // Chuẩn hóa ../media, /word/media, media/ về word/media/.
              const segs = (target.startsWith("/") ? target.slice(1) : "word/" + target).split("/");
              const norm = [];
              for (const seg of segs) {
                if (seg === "..") norm.pop();
                else if (seg && seg !== ".") norm.push(seg);
              }
              embedToTarget[id] = norm.join("/");
            }
          }
        }
        // Chỉ trích ảnh thật sự được dùng trong phần (theo thứ tự xuất
        // hiện), không trích media thừa không ai tham chiếu.
        const partDoc = new DOMParser().parseFromString(partXml, "application/xml");
        const embedIds = [];
        for (const n of partDoc.getElementsByTagName("*")) {
          if (examNodeIn(n, "Fallback")) continue;
          if (n.localName !== "blip" && n.localName !== "imagedata") continue;
          const embed = examAttrByLocalName(n, "embed") || examAttrByLocalName(n, "id");
          if (embed) {
            if (!embedIds.includes(embed)) embedIds.push(embed);
          } else if (examAttrByLocalName(n, "link")) {
            warnings.push(`ảnh liên kết ngoài trong ${label} (${part}) không nhúng trong file nên không trích được — thầy chèn ảnh trực tiếp vào Word rồi nhập lại`);
          }
        }
        for (const embedId of embedIds) {
          const target = embedToTarget[embedId];
          const data = target ? entries.get(target) : null;
          if (!target || !data || !target.includes("/media/")) {
            skipped.push(`ảnh trong ${label} (${part}, quan hệ ${embedId}) không có file ảnh nhúng tương ứng`);
            continue;
          }
          if (!targetToImageId[target]) {
            const mime = examImageMime(data);
            if (!mime) {
              skipped.push(`${target} trong ${label} (không phải PNG/JPEG/GIF/WebP)`);
              continue;
            }
            if (data.length > 512 * 1024) {
              skipped.push(`${target} trong ${label} (${Math.round(data.length / 1024)} KB, vượt 512 KB/ảnh)`);
              continue;
            }
            if (images.length >= 20 || total + data.length > 1024 * 1024) {
              skipped.push(`${target} trong ${label} (vượt giới hạn 20 ảnh / tổng 1 MB)`);
              continue;
            }
            const imageId = `img${images.length + 1}`;
            images.push({ id: imageId, mime, data_b64: examBytesToBase64(data) });
            targetToImageId[target] = imageId;
            total += data.length;
          }
          const imageId = targetToImageId[target];
          embedMaps[part][embedId] = imageId;
          if (part !== "word/document.xml"
            && !extraMarkers.some(m => m.imageId === imageId && m.label === label)) {
            extraMarkers.push({ imageId, label, part });
          }
        }
      }
      for (const marker of extraMarkers) {
        warnings.push(`ảnh trong ${marker.label} (${marker.part}) đã trích thành mốc [[IMG:${marker.imageId}]] đặt ở ${marker.label === "đầu trang" ? "đầu" : "cuối"} văn bản đề — thầy chuyển mốc vào đúng câu cần hình, hoặc xóa mốc nếu đó là logo/trang trí`);
      }
      return {
        images,
        embedMaps,
        embedMap: embedMaps["word/document.xml"] || {},
        skipped,
        warnings,
        extraMarkers,
      };
    }

    async function examDocxToText(file) {
      const entries = await examUnzip(await file.arrayBuffer());
      const extracted = examDocxExtractImages(entries);
      examState.images = extracted.images;
      examState.docxEmbedMap = extracted.embedMap;
      examState.docxSkippedImages = extracted.skipped;
      examState.docxWarnings = extracted.warnings;
      const xml = examXmlText(entries, "word/document.xml");
      if (!xml) throw new Error("File .docx thiếu word/document.xml, có thể file hỏng hoặc không phải Word.");
      const doc = new DOMParser().parseFromString(xml, "application/xml");
      const body = doc.getElementsByTagName("*");
      let bodyEl = null;
      for (const node of body) if (node.localName === "body") { bodyEl = node; break; }
      if (!bodyEl) throw new Error("Không đọc được nội dung chính của file Word.");
      const numbering = examDocxNumbering(entries);
      const lines = [];
      for (const child of bodyEl.children) {
        if (child.localName === "p") {
          const info = examParagraphInfo(child, extracted.embedMap);
          let text = info.text;
          if (!text) continue;
          const prefix = numbering.prefix(child);
          if (prefix && !/^(câu|question)\s*\d+/i.test(text) && !/^[A-Ha-h][.)]\s/.test(text)) {
            // Số thập phân ở cấp đoạn văn thường là số câu; chữ cái là
            // phương án/ý. Tiền tố lvlText chứa sẵn "Câu" thì giữ nguyên.
            text = (/^\d+[.)]\s*$/.test(prefix.trim() + " ") || /^\d+\.?\s$/.test(prefix))
              ? `Câu ${prefix.trim().replace(/[.)]$/, "")}: ${text}`
              : prefix + text;
          }
          // Gạch chân phương án = đáp án đúng -> dấu * cho bộ phân tích.
          if (info.underlined && /^[A-Ha-h][.)]\s/.test(text)) text = "*" + text;
          lines.push(text);
        } else if (child.localName === "tbl") {
          for (const tr of child.children) {
            if (tr.localName !== "tr") continue;
            const cells = [];
            for (const tc of tr.children) {
              if (tc.localName !== "tc") continue;
              const parts = [];
              for (const p of tc.getElementsByTagName("*")) {
                // Đoạn trong hộp văn bản đã nằm trong đoạn ngoài chứa nó;
                // đọc riêng nữa sẽ trùng chữ/ảnh. Bản Fallback cũng bỏ.
                if (p.localName === "p" && !examNodeIn(p, "txbxContent") && !examNodeIn(p, "Fallback")) {
                  const text = examParagraphText(p, extracted.embedMap);
                  if (text) parts.push(text);
                }
              }
              cells.push(parts.join(" "));
            }
            const row = cells.join("\t").trim();
            if (row) lines.push(row);
          }
        }
      }
      // Mốc ảnh đầu trang đặt ở đầu, chân trang ở cuối văn bản (kèm
      // cảnh báo ở examState.docxWarnings) để thầy chuyển/xóa, thay vì
      // bỏ ảnh lặng lẽ hay tự gắn vào một câu bất kỳ.
      const headMarkers = extracted.extraMarkers
        .filter(m => m.label === "đầu trang").map(m => `[[IMG:${m.imageId}]]`);
      const footMarkers = extracted.extraMarkers
        .filter(m => m.label === "chân trang").map(m => `[[IMG:${m.imageId}]]`);
      return [...headMarkers, ...lines, ...footMarkers].join("\n");
    }

    async function examImportFile(input) {
      const file = input.files && input.files[0];
      input.value = "";
      if (!file) return;
      try {
        const lower = file.name.toLowerCase();
        let text;
        if (lower.endsWith(".docx")) text = await examDocxToText(file);
        else if (lower.endsWith(".txt")) {
          examState.images = [];
          examState.docxSkippedImages = [];
          examState.docxWarnings = [];
          text = await file.text();
        }
        else throw new Error("Chỉ nhập được file đề .docx hoặc .txt.");
        document.getElementById("exam-text").value = text;
        const titleEl = document.getElementById("exam-title");
        if (!titleEl.value.trim()) titleEl.value = file.name.replace(/\.(docx|txt)$/i, "");
        const imageNote = examState.images && examState.images.length
          ? ` Đã trích ${examState.images.length} ảnh nhúng (mốc [[IMG:...]] trong văn bản).`
          : "";
        const skippedNote = examState.docxSkippedImages && examState.docxSkippedImages.length
          ? ` Ảnh bị bỏ: ${examState.docxSkippedImages.join("; ")}. Thầy giảm kích thước ảnh trong Word rồi nhập lại.`
          : "";
        const warningNote = examState.docxWarnings && examState.docxWarnings.length
          ? ` Lưu ý: ${examState.docxWarnings.join("; ")}.`
          : "";
        examSetStatus(`${examIsDemo()?"[Demo] ":""}Đã đọc file “${file.name}” vào ô nội dung đề.${imageNote}${skippedNote}${warningNote} Thầy kiểm tra/sửa rồi bấm Xem trước.`,
          !!((examState.docxSkippedImages && examState.docxSkippedImages.length)
            || (examState.docxWarnings && examState.docxWarnings.length)));
      } catch (err) {
        examSetStatus(`Không đọc được file đề: ${err.message}`, true);
      }
    }

    async function examXlsxToRows(file) {
      const entries = await examUnzip(await file.arrayBuffer());
      const shared = [];
      const sharedXml = examXmlText(entries, "xl/sharedStrings.xml");
      if (sharedXml) {
        const doc = new DOMParser().parseFromString(sharedXml, "application/xml");
        for (const si of doc.getElementsByTagName("*")) {
          if (si.localName !== "si") continue;
          let text = "";
          for (const t of si.getElementsByTagName("*")) if (t.localName === "t") text += t.textContent;
          shared.push(text);
        }
      }
      // Trang tính đầu tiên theo workbook.xml + quan hệ, không mặc
      // định sheet1.xml (file thật có thể đặt tên sheet2/sheet3...).
      let sheetXml = null;
      const workbookXml = examXmlText(entries, "xl/workbook.xml");
      const workbookRels = examXmlText(entries, "xl/_rels/workbook.xml.rels");
      if (workbookXml && workbookRels) {
        const wb = new DOMParser().parseFromString(workbookXml, "application/xml");
        const rels = new DOMParser().parseFromString(workbookRels, "application/xml");
        let firstRelId = "";
        for (const n of wb.getElementsByTagName("*")) {
          if (n.localName === "sheet") {
            firstRelId = n.getAttribute("r:id") || n.getAttribute("id") || "";
            break;
          }
        }
        for (const rel of rels.getElementsByTagName("*")) {
          if (rel.localName === "Relationship" && rel.getAttribute("Id") === firstRelId) {
            let target = rel.getAttribute("Target") || "";
            target = target.startsWith("/") ? target.slice(1)
              : (target.startsWith("xl/") ? target : "xl/" + target.replace(/^\.\//, ""));
            sheetXml = examXmlText(entries, target);
          }
        }
      }
      if (!sheetXml) sheetXml = examXmlText(entries, "xl/worksheets/sheet1.xml");
      if (!sheetXml) {
        for (const name of entries.keys()) {
          if (/^xl\/worksheets\/[^/]+\.xml$/.test(name)) { sheetXml = examXmlText(entries, name); break; }
        }
      }
      if (!sheetXml) throw new Error("File .xlsx không có trang tính nào đọc được.");
      const doc = new DOMParser().parseFromString(sheetXml, "application/xml");
      const rows = [];
      for (const rowEl of doc.getElementsByTagName("*")) {
        if (rowEl.localName !== "row") continue;
        const cells = [];
        for (const c of rowEl.children) {
          if (c.localName !== "c") continue;
          const ref = c.getAttribute("r") || "";
          const letters = (ref.match(/^[A-Z]+/) || [""])[0];
          let col = 0;
          for (const ch of letters) col = col * 26 + (ch.charCodeAt(0) - 64);
          col = Math.max(0, col - 1);
          const type = c.getAttribute("t") || "";
          let value = "";
          for (const child of c.children) {
            if (child.localName === "v") value = child.textContent;
            else if (child.localName === "is") {
              for (const t of child.getElementsByTagName("*")) if (t.localName === "t") value += t.textContent;
            }
          }
          if (type === "s") value = shared[parseInt(value, 10)] || "";
          while (cells.length < col) cells.push("");
          cells[col] = String(value).trim();
        }
        if (cells.some(v => v !== "")) rows.push(cells);
      }
      return rows;
    }

    // ---------- Danh sách lớp ----------
    function examParseDelimited(text) {
      const firstLine = (text.split(/\r?\n/).find(l => l.trim()) || "");
      const counts = [";", "\t", ","].map(d => [d, firstLine.split(d).length - 1]);
      counts.sort((a, b) => b[1] - a[1]);
      const delimiter = counts[0][1] > 0 ? counts[0][0] : ",";
      const rows = [];
      let row = [], cell = "", inQuotes = false;
      const src = text.replace(/^\uFEFF/, "");
      for (let i = 0; i < src.length; i++) {
        const ch = src[i];
        if (inQuotes) {
          if (ch === '"' && src[i + 1] === '"') { cell += '"'; i++; }
          else if (ch === '"') inQuotes = false;
          else cell += ch;
        } else if (ch === '"') inQuotes = true;
        else if (ch === delimiter) { row.push(cell.trim()); cell = ""; }
        else if (ch === "\n" || ch === "\r") {
          if (ch === "\r" && src[i + 1] === "\n") i++;
          row.push(cell.trim()); cell = "";
          if (row.some(v => v !== "")) rows.push(row);
          row = [];
        } else cell += ch;
      }
      row.push(cell.trim());
      if (row.some(v => v !== "")) rows.push(row);
      return rows;
    }

    function examRowsToRoster(rows) {
      const clean = rows.map(r => r.map(v => String(v ?? "").trim())).filter(r => r.some(v => v !== ""));
      if (!clean.length) return [];
      let idCol = 0, nameCol = 1, machineCol = 2, attendanceCol = -1, start = 0;
      // Tiêu đề có thể không ở dòng đầu (dòng tên trường/lớp phía trên)
      // và "Mã học sinh" chứa cả chữ "học sinh" nên cột tên phải ưu
      // tiên "họ tên" và loại cột mã.
      let headerAt = -1;
      for (let i = 0; i < Math.min(clean.length, 6); i++) {
        const h = clean[i].map(v => v.toLowerCase());
        const hasName = h.some(v => /họ\s*(và\s*)?tên|họ tên|^tên$|^name$/.test(v));
        const hasId = h.some(v => /mã|sbd|^id$|stt/.test(v));
        if (hasName && (hasId || h.some(v => /máy|lớp/.test(v)))) { headerAt = i; break; }
        if (hasName && headerAt < 0) headerAt = i;
      }
      if (headerAt >= 0) {
        const header = clean[headerAt].map(v => v.toLowerCase());
        start = headerAt + 1;
        idCol = header.findIndex(v => /mã|sbd|^id$/.test(v));
        nameCol = header.findIndex(v => /họ\s*(và\s*)?tên|họ tên/.test(v));
        if (nameCol < 0) nameCol = header.findIndex((v, idx) => idx !== idCol && /tên|học sinh|^name$/.test(v) && !/mã/.test(v));
        machineCol = header.findIndex(v => /máy/.test(v));
        attendanceCol = header.findIndex(v => /trạng thái|vắng|miễn/.test(v));
        if (nameCol < 0) nameCol = idCol === 0 ? 1 : 0;
      } else if (clean[0].length === 1) {
        idCol = -1; nameCol = 0; machineCol = -1;
      } else if (clean[0].length === 2) {
        machineCol = -1;
      }
      const roster = [];
      for (let i = start; i < clean.length; i++) {
        const r = clean[i];
        const name = nameCol >= 0 ? (r[nameCol] || "") : "";
        if (!name || /^(họ\s*(và\s*)?tên|tổng|ghi chú)$/i.test(name)) continue;
        roster.push({
          student_id: (idCol >= 0 && r[idCol]) ? r[idCol] : `HS${String(roster.length + 1).padStart(2, "0")}`,
          name,
          machine_id: machineCol >= 0 ? (r[machineCol] || "") : "",
          attendance_status: (()=>{const v=attendanceCol>=0?String(r[attendanceCol]||"").toLowerCase():""; return /miễn|exempt/.test(v)?"exempt":(/vắng|absent/.test(v)?"absent":"present");})(),
        });
      }
      return roster;
    }

    function examSetRoster(roster, sourceLabel) {
      examState.roster = roster;
      renderExamRoster();
      examSetStatus(roster.length
        ? `${examIsDemo()?"[Demo] ":""}Đã đọc ${roster.length} học sinh từ ${sourceLabel}. Bấm “Gán máy theo thứ tự máy online” hoặc chọn máy từng dòng.`
        : `Không đọc được học sinh nào từ ${sourceLabel}. Mỗi dòng cần: Mã, Họ tên (Máy không bắt buộc).`,
        !roster.length);
    }

    async function examRosterFile(input) {
      const file = input.files && input.files[0];
      input.value = "";
      if (!file) return;
      try {
        const lower = file.name.toLowerCase();
        let rows;
        if (lower.endsWith(".xlsx")) rows = await examXlsxToRows(file);
        else if (lower.endsWith(".csv") || lower.endsWith(".txt")) rows = examParseDelimited(await file.text());
        else throw new Error("Chỉ nhập được danh sách lớp .csv, .txt hoặc .xlsx.");
        examSetRoster(examRowsToRoster(rows), `file “${file.name}”`);
      } catch (err) {
        examSetStatus(`Không đọc được danh sách lớp: ${err.message}`, true);
      }
    }

    function examRosterFromPaste() {
      const text = document.getElementById("exam-roster-text").value;
      if (!text.trim()) { examSetStatus("Ô dán danh sách lớp đang trống.", true); return; }
      examSetRoster(examRowsToRoster(examParseDelimited(text)), "danh sách đã dán");
    }

    function examOnlineStations() {
      return (Array.isArray(stations) ? stations : [])
        .filter(s => s && s.machineId && s.status !== "offline")
        .slice()
        .sort((a, b) => {
          const na = parseInt(a.machine_number, 10), nb = parseInt(b.machine_number, 10);
          if (!Number.isNaN(na) && !Number.isNaN(nb) && na !== nb) return na - nb;
          return String(a.machineId).localeCompare(String(b.machineId));
        });
    }

    function examAssignMachines() {
      if (!examState.roster.length) { examSetStatus("Chưa có danh sách lớp để gán máy.", true); return; }
      const online = examOnlineStations();
      let next=0;
      examState.roster.forEach(student => {
        if((student.attendance_status||"present")==="present"){ student.machine_id = online[next] ? online[next].machineId : ""; next++; }
        else student.machine_id="";
      });
      renderExamRoster();
      const presentCount=examState.roster.filter(st=>(st.attendance_status||"present")==="present").length;
      const missing = presentCount - online.length;
      examSetStatus(missing > 0
        ? `${examIsDemo()?"[Demo] ":""}Chỉ có ${online.length} máy đang trực tuyến cho ${presentCount} học sinh có mặt: ${missing} em chưa có máy. Thầy bật thêm máy hoặc đánh dấu Vắng/Miễn thi, không xóa dòng.`
        : `${examIsDemo()?"[Demo] ":""}Đã gán ${presentCount} học sinh có mặt vào máy theo thứ tự số máy; vắng/miễn thi giữ nguyên dòng.`,
        missing > 0);
    }

    function examRosterMachineChanged(idx, select) {
      if (examState.roster[idx]) examState.roster[idx].machine_id = select.value;
    }
    function examRosterAttendanceChanged(idx, select) {
      const st=examState.roster[idx]; if(!st)return;
      st.attendance_status=select.value;
      if(select.value!=="present") st.machine_id="";
      renderExamRoster();
    }

    function examRosterRemove(idx) {
      examState.roster.splice(idx, 1);
      renderExamRoster();
    }

    function renderExamRoster() {
      const box = document.getElementById("exam-roster");
      if (!box) return;
      if (!examState.roster.length) {
        box.innerHTML = `<span class="panel-note">Chưa có danh sách lớp.</span>`;
        return;
      }
      const online = examOnlineStations();
      const optionsFor = current => {
        let html = `<option value="">— chưa gán máy —</option>`;
        const seen = new Set();
        for (const s of online) {
          seen.add(s.machineId);
          html += `<option value="${escapeHtml(s.machineId)}"${s.machineId === current ? " selected" : ""}>Máy ${escapeHtml(s.machine_number || s.machineId)} (${escapeHtml(s.machineId)})</option>`;
        }
        if (current && !seen.has(current)) {
          html += `<option value="${escapeHtml(current)}" selected>${escapeHtml(current)} (đang ngoại tuyến)</option>`;
        }
        return html;
      };
      box.innerHTML =
        `<table style="width:100%;border-collapse:collapse;font-size:.78rem"><thead><tr>` +
        ["STT", "Mã HS", "Họ tên", "Trạng thái", "Máy", ""].map(h =>
          `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        examState.roster.map((student, idx) =>
          `<tr><td style="padding:.2rem .4rem">${idx + 1}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(student.student_id)}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(student.name)}</td>` +
          `<td style="padding:.2rem .4rem"><select onchange="examRosterAttendanceChanged(${idx}, this)" title="Có mặt, vắng hoặc miễn thi; vắng/miễn thi giữ dòng và thứ tự bảng điểm" style="border:1px solid #cde3e9;border-radius:.45rem;background:#f8fbfc;padding:.25rem .4rem"><option value="present"${(student.attendance_status||"present")==="present"?" selected":""}>Có mặt</option><option value="absent"${student.attendance_status==="absent"?" selected":""}>Vắng</option><option value="exempt"${student.attendance_status==="exempt"?" selected":""}>Miễn thi</option></select></td>` +
          `<td style="padding:.2rem .4rem"><select onchange="examRosterMachineChanged(${idx}, this)" ${(student.attendance_status||"present")!=="present"?"disabled":""} title="Máy của học sinh này" style="border:1px solid #cde3e9;border-radius:.45rem;background:#f8fbfc;padding:.25rem .4rem">${optionsFor(student.machine_id)}</select></td>` +
          `<td style="padding:.2rem .4rem"><button class="panel-btn" onclick="examRosterRemove(${idx})" title="Xóa dòng nhập sai khỏi danh sách (học sinh vắng thì chọn Vắng, không xóa)">Bỏ dòng sai</button></td></tr>`).join("") +
        `</tbody></table>`;
    }


    // ---------- Thi thực hành hỗn hợp (đợt 3) ----------
    function examPracticalToggle() {
      const enabled = document.getElementById("exam-practical-enabled").checked;
      document.getElementById("exam-practical-config").classList.toggle("hidden", !enabled);
    }

    async function examPracticalStarterFiles(input) {
      if (examIsDemo()) { input.value=""; examDemoStatus("Không đọc file dữ liệu thực hành thật trong Demo; danh sách file mẫu giữ nguyên"); return; }
      const files = Array.from(input.files || []);
      const total = files.reduce((sum, file) => sum + file.size, 0);
      if (total > 8 * 1024 * 1024) {
        examSetStatus("Tổng file dữ liệu ban đầu vượt 8 MB. Thầy chọn file nhỏ hơn hoặc nén dữ liệu lại.", true);
        input.value = "";
        examState.practicalStarterFiles = [];
        document.getElementById("exam-practical-starter-list").textContent = "";
        return;
      }
      try {
        examState.practicalStarterFiles = await Promise.all(files.map(file => new Promise((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve({
            relative_path: file.name,
            size: file.size,
            data_b64: String(reader.result || "").split(",")[1] || "",
          });
          reader.onerror = () => reject(new Error(`Không đọc được file ${file.name}`));
          reader.readAsDataURL(file);
        })));
        document.getElementById("exam-practical-starter-list").textContent =
          examState.practicalStarterFiles.length
            ? `File dữ liệu sẽ gửi: ${examState.practicalStarterFiles.map(f => `${f.relative_path} (${Math.ceil(f.size / 1024)} KB)`).join(", ")}`
            : "";
      } catch (err) {
        examSetStatus(err.message, true);
      }
    }

    function examPracticalSample() {
      document.getElementById("exam-practical-enabled").checked = true;
      examPracticalToggle();
      document.getElementById("exam-practical-instructions").value =
        "Mở thư mục ca thi, hoàn thành BaiLam.docx và BangDiem.xlsx đúng tên rồi nộp bài. File dữ liệu ban đầu nằm trong cùng thư mục.";
      document.getElementById("exam-practical-required").value = "BaiLam.docx\nBangDiem.xlsx";
      document.getElementById("exam-practical-criteria").value =
        "Hoàn thành file Word | 2.5\nHoàn thành bảng tính Excel | 2.5";
      document.getElementById("exam-practical-checks").value = [
        "1 | doc_heading_contains | BaiLam.docx | | | BÀI LÀM | 1 | Có tiêu đề BÀI LÀM",
        "1 | doc_table_count | BaiLam.docx | | | 1 | 0.5 | Có ít nhất 1 bảng",
        "2 | sheet_exists | BangDiem.xlsx | Diem | | | 0.5 | Có trang tính Diem",
        "2 | cell_formula_contains | BangDiem.xlsx | Diem | D2 | SUM | 1 | Ô D2 dùng SUM",
        "2 | cell_value | BangDiem.xlsx | Diem | D2 | 30 | 1 | Ô D2 bằng 30",
      ].join("\n");
      examSetStatus("Đã điền mẫu Word + Excel. Thầy sửa tên file, tiêu chí và giá trị kiểm tra theo đề của mình trước khi phát.");
    }

    function examPracticalConfig() {
      if (!document.getElementById("exam-practical-enabled").checked) return null;
      const lines = id => document.getElementById(id).value.split(/\r?\n/).map(s => s.trim()).filter(Boolean);
      const criteria = lines("exam-practical-criteria").map((line, idx) => {
        const parts = line.split("|").map(s => s.trim());
        return {
          id: `c${idx + 1}`,
          label: parts[0] || "",
          max_milli: Math.round(parseFloat(String(parts[1] || "").replace(",", ".")) * 1000),
        };
      });
      const checks = lines("exam-practical-checks").map((line, idx) => {
        const parts = line.split("|").map(s => s.trim());
        const criterionIndex = parseInt(parts[0], 10) - 1;
        return {
          id: `k${idx + 1}`,
          criterion_id: criteria[criterionIndex] ? criteria[criterionIndex].id : "",
          kind: parts[1] || "",
          relative_path: parts[2] || "",
          sheet: parts[3] || "",
          cell: parts[4] || "",
          expected: parts[5] || "",
          points_milli: Math.round(parseFloat(String(parts[6] || "").replace(",", ".")) * 1000),
          label: parts[7] || parts[1] || `Kiểm tra ${idx + 1}`,
        };
      });
      return {
        enabled: true,
        instructions: document.getElementById("exam-practical-instructions").value.trim(),
        theory_points_milli: Math.round(parseFloat(document.getElementById("exam-practical-theory-points").value) * 1000),
        practical_points_milli: Math.round(parseFloat(document.getElementById("exam-practical-points").value) * 1000),
        allowed_apps: Array.from(document.querySelectorAll(".exam-practical-app:checked")).map(el => el.value),
        lock_internet: document.getElementById("exam-practical-lock-internet").checked,
        lock_usb: document.getElementById("exam-practical-lock-usb").checked,
        block_other_apps: document.getElementById("exam-practical-block-apps").checked,
        autosave_secs: parseInt(document.getElementById("exam-practical-autosave").value, 10),
        required_files: lines("exam-practical-required").map(relative_path => ({ relative_path, min_bytes: 1 })),
        starter_files: examState.practicalStarterFiles || [],
        criteria,
        checks,
      };
    }

    function examPracticalProblems() {
      const config = examPracticalConfig();
      if (!config) return [];
      const problems = [];
      if (!(config.theory_points_milli >= 0)) problems.push("Điểm lý thuyết quy đổi chưa hợp lệ.");
      if (!(config.practical_points_milli > 0)) problems.push("Điểm thực hành phải lớn hơn 0.");
      if (!config.allowed_apps.length) problems.push("Thầy chọn ít nhất một ứng dụng thực hành được phép.");
      if (!(config.autosave_secs >= 15 && config.autosave_secs <= 600)) problems.push("Chu kỳ tự sao lưu phải từ 15 đến 600 giây.");
      if (!config.required_files.length) problems.push("Thầy nhập ít nhất một file bài làm bắt buộc đúng tên.");
      if (!config.criteria.length) problems.push("Thầy nhập ít nhất một tiêu chí chấm thực hành.");
      const criteriaTotal = config.criteria.reduce((sum, c) => sum + (c.max_milli || 0), 0);
      if (criteriaTotal !== config.practical_points_milli) {
        problems.push(`Tổng điểm tiêu chí (${criteriaTotal / 1000}) phải bằng điểm thực hành (${config.practical_points_milli / 1000}).`);
      }
      for (const criterion of config.criteria) {
        if (!criterion.label || !(criterion.max_milli > 0)) problems.push("Mỗi tiêu chí cần tên và điểm lớn hơn 0.");
        const checkTotal = config.checks.filter(c => c.criterion_id === criterion.id)
          .reduce((sum, c) => sum + (c.points_milli || 0), 0);
        if (checkTotal > criterion.max_milli) {
          problems.push(`Tổng điểm kiểm tra tự động của tiêu chí “${criterion.label}” vượt điểm tối đa tiêu chí.`);
        }
      }
      for (const check of config.checks) {
        if (!check.criterion_id || !check.kind || !check.relative_path || !(check.points_milli > 0)) {
          problems.push(`Dòng kiểm tra tự động “${check.label}” chưa đủ số tiêu chí/loại/file/điểm.`);
        }
      }
      return problems;
    }

    async function loadExamPractical() {
      if (examIsDemo()) { activateDemoExam(); renderExamPractical(); examDemoStatus("Đã tải bài thực hành mẫu"); return; }
      try {
        const data = await examApi("/api/exam/practical-queue");
        examState.practicalItems = Array.isArray(data.items) ? data.items : [];
        examState.practicalFolder = data.folder || "";
        renderExamPractical();
      } catch (err) {
        examSetStatus(`Không tải được bài thực hành: ${err.message}`, true);
      }
    }

    function examPracticalStatusLabel(status) {
      return {
        not_started: "Chưa bắt đầu", waiting: "Đang chờ", autosaved: "Đã tự sao lưu",
        submitted: "Đã nộp, đang xóa bản học sinh", collected: "Đã thu, đang xóa bản học sinh",
        deleted: "Đã thu đủ và xóa bản học sinh", incomplete: "Chưa đủ file — giữ bản học sinh",
        error: "Lỗi — giữ bản học sinh", reopened: "Đã mở lại",
      }[status] || status || "Chưa có";
    }

    function renderExamPractical() {
      const box = document.getElementById("exam-practical");
      if (!box) return;
      if (!examState.session || !examState.session.practical_enabled) {
        box.innerHTML = `<span class="panel-note">Ca hiện tại không có phần thực hành.</span>`;
        return;
      }
      if (!examState.practicalItems || !examState.practicalItems.length) {
        box.innerHTML = `<span class="panel-note">Chưa tải bài thực hành. Thầy bấm “Tải bài thực hành”.</span>`;
        return;
      }
      box.innerHTML = examState.practicalItems.map((item, idx) => {
        const files = (item.files || []).map(f =>
          `<li>${escapeHtml(f.relative_path)} — ${f.size} byte ` +
          `<button class="panel-btn" onclick="examDownloadPracticalFile(decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(f.relative_path)}'))" title="Tải riêng file này của học sinh để mở chấm; app kiểm chứng dung lượng và SHA-256 trước khi tải">Tải / xem file này</button>` +
          `<br><span class="panel-note">SHA-256 ${escapeHtml(f.sha256)}</span></li>`).join("");
        const checks = (item.checks || []).map(c => {
          // status phân biệt đạt / chưa đạt / không kết luận được;
          // bản cũ chỉ có passed thì suy ra đạt/chưa đạt như trước.
          const status = c.status || (c.passed ? "passed" : "failed");
          const mark = status === "passed" ? "✓" : (status === "inconclusive" ? "?" : "✗");
          const color = status === "passed" ? "#15803d" : (status === "inconclusive" ? "#b45309" : "#b91c1c");
          const label = c.status_label || (status === "passed" ? "Đạt" : (status === "inconclusive" ? "Không kết luận được" : "Chưa đạt"));
          return `<li style="color:${color}"><strong>${mark} ${escapeHtml(c.label)} — ${escapeHtml(label)}</strong> — ${(c.points_milli || 0) / 1000}/${(c.max_milli || 0) / 1000} điểm · ${escapeHtml(c.detail || "")}</li>`;
        }).join("");
        const criteria = (item.criteria || []).map((criterion, cidx) => {
          const current = examDraft(examDraftKey('practical-points', item.machine_id, criterion.id),
            criterion.points_milli === null || criterion.points_milli === undefined
              ? "" : criterion.points_milli / 1000);
          const commentDraft = examDraft(examDraftKey('practical-comment', item.machine_id, criterion.id), criterion.comment || "");
          return `<div class="panel-actions" style="margin-top:.25rem;align-items:center">
            <span style="flex:1;min-width:220px"><strong>${escapeHtml(criterion.label)}</strong> · tối đa ${criterion.max_milli / 1000} · tự động gợi ý ${criterion.auto_milli / 1000}</span>
            <label style="flex-direction:row;align-items:center;gap:.3rem">Điểm
              <input id="exam-practical-points-${idx}-${cidx}" type="number" min="0" max="${criterion.max_milli / 1000}" step="0.25" value="${escapeHtml(current)}" oninput="examSaveDraft(examDraftKey('practical-points', decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(criterion.id)}')), this.value)" style="width:80px" title="Điểm giáo viên quyết định cho tiêu chí này" />
            </label>
            <input id="exam-practical-comment-${idx}-${cidx}" type="text" maxlength="300" value="${escapeHtml(commentDraft)}" oninput="examSaveDraft(examDraftKey('practical-comment', decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(criterion.id)}')), this.value)" placeholder="Nhận xét" style="flex:1;min-width:160px;border:1px solid #cde3e9;border-radius:.55rem;background:#f8fbfc;padding:.38rem .5rem" />
            <button class="panel-btn panel-btn-primary" onclick="examSavePracticalScore(${idx},${cidx})" title="Lưu điểm tiêu chí này">Lưu tiêu chí</button>
          </div>`;
        }).join("");
        return `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.55rem .7rem;margin-top:.45rem">
          <strong>${escapeHtml(item.name)}</strong> (${escapeHtml(item.student_id)} · máy ${escapeHtml(item.machine_id)})
          · ${escapeHtml(examPracticalStatusLabel(item.status))}
          · tự động ${(item.auto_milli || 0) / 1000}
          · giáo viên ${item.manual_milli === null || item.manual_milli === undefined ? "chưa chấm đủ" : item.manual_milli / 1000}
          · tính vào tổng ${(item.final_milli || 0) / 1000}${item.pending ? " (tạm tính, chờ chấm)" : ""}
          ${item.message ? `<div class="panel-note">${escapeHtml(item.message)}</div>` : ""}
          ${item.warning ? `<div style="color:#b45309;font-weight:800">${escapeHtml(item.warning)}</div>` : ""}
          ${item.inconclusive_checks ? `<div style="color:#b45309;font-weight:800">Có ${item.inconclusive_checks} kiểm tra tự động không kết luận được — thầy mở file chấm tay, không coi là chưa đạt.</div>` : ""}
          ${item.missing && item.missing.length ? `<div style="color:#b91c1c;font-weight:800">Thiếu file bắt buộc: ${item.missing.map(escapeHtml).join(", ")} — không xóa bản học sinh.</div>` : ""}
          ${files ? `<div><strong>File đã lưu trên máy giáo viên</strong><ul style="margin:.25rem 0 .25rem 1.1rem">${files}</ul></div>` : `<div class="panel-note">Chưa có file thực hành đã lưu.</div>`}
          ${checks ? `<div><strong>Kiểm tra tự động gợi ý</strong><ul style="margin:.25rem 0 .25rem 1.1rem">${checks}</ul></div>` : ""}
          ${criteria}
          <div class="panel-actions">
            <button class="panel-btn" onclick="examAcceptPracticalAuto(${idx})" title="Điền điểm tự động gợi ý vào các tiêu chí chưa chấm; thầy vẫn sửa từng tiêu chí sau đó">Chấp nhận điểm tự động cho tiêu chí chưa chấm</button>
            <button class="panel-btn" onclick="examPracticalAutosaveOne(decodeURIComponent('${encodeInlineArg(item.machine_id)}'))" title="Yêu cầu máy này gửi ngay bản sao lưu file thực hành; không xóa file học sinh">Tự sao lưu ngay máy này</button>
          </div>
        </div>`;
      }).join("");
    }

    async function examDownloadPracticalFile(machineId, relativePath) {
      if (examIsDemo()) { examDemoStatus(`Không tải file thực hành mẫu ${relativePath} của ${machineId}; nút chỉ mô phỏng`); return; }
      try {
        const res = await fetch(`${API_BASE}/api/exam/practical-file-download`, {
          method: "POST", cache: "no-store",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify({ machine_id: machineId, relative_path: relativePath }),
        });
        if (!res.ok) {
          let detail = `HTTP ${res.status}`;
          try { detail = (await res.json()).error || detail; } catch (e) {}
          throw new Error(detail);
        }
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        const disposition = res.headers.get("Content-Disposition") || "";
        const named = disposition.match(/filename="([^"]+)"/);
        a.download = named ? named[1] : (relativePath.split(/[\\/]/).pop() || "bai-thuc-hanh");
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 4000);
        examSetStatus(`Đã tải riêng file ${relativePath}. Thầy mở file vừa tải để chấm.`);
      } catch (err) {
        examSetStatus(`Không tải được file thực hành: ${err.message}`, true);
      }
    }

    async function examSavePracticalScore(idx, cidx) {
      if (examIsDemo()) {
        const item0=examState.practicalItems[idx], crit0=item0&&item0.criteria[cidx]; if(!item0||!crit0)return;
        const pts=parseFloat(document.getElementById(`exam-practical-points-${idx}-${cidx}`).value);
        if(Number.isNaN(pts)||pts<0||pts*1000>crit0.max_milli){examSetStatus(`[Demo] Điểm tiêu chí mẫu phải từ 0 đến ${crit0.max_milli/1000}.`,true);return;}
        crit0.points_milli=Math.round(pts*1000); crit0.comment=document.getElementById(`exam-practical-comment-${idx}-${cidx}`).value.trim();
        item0.pending=item0.criteria.some(c=>c.points_milli===null||c.points_milli===undefined);
        renderExamPractical(); examDemoStatus(`Đã mô phỏng lưu ${pts} điểm tiêu chí mẫu “${crit0.label}” của ${item0.name}`); return;
      }
      const item = examState.practicalItems[idx];
      const criterion = item && item.criteria[cidx];
      if (!item || !criterion) return;
      const points = parseFloat(document.getElementById(`exam-practical-points-${idx}-${cidx}`).value);
      if (Number.isNaN(points) || points < 0 || points * 1000 > criterion.max_milli) {
        examSetStatus(`Điểm tiêu chí “${criterion.label}” của ${item.name} phải từ 0 đến ${criterion.max_milli / 1000}.`, true);
        return;
      }
      try {
        await examApi("/api/exam/practical-score", {
          machine_id: item.machine_id,
          criterion_id: criterion.id,
          points_milli: Math.round(points * 1000),
          comment: document.getElementById(`exam-practical-comment-${idx}-${cidx}`).value.trim(),
        });
        delete examState.drafts[examDraftKey('practical-points', item.machine_id, criterion.id)]; delete examState.drafts[examDraftKey('practical-comment', item.machine_id, criterion.id)];
        examSetStatus(`Đã lưu ${points} điểm tiêu chí “${criterion.label}” của ${item.name}.`);
        await loadExamPractical();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không lưu được điểm thực hành: ${err.message}`, true);
      }
    }

    async function examAcceptPracticalAuto(idx) {
      if (examIsDemo()) { const item0=examState.practicalItems[idx]; if(!item0)return; item0.criteria.forEach(c=>{if(c.points_milli===null||c.points_milli===undefined)c.points_milli=c.auto_milli;}); item0.pending=false; renderExamPractical(); examDemoStatus(`Đã mô phỏng chấp nhận điểm tự động mẫu cho ${item0.name}`); return; }
      const item = examState.practicalItems[idx];
      if (!item) return;
      try {
        await examApi("/api/exam/practical-accept-auto", { machine_id: item.machine_id });
        examSetStatus(`Đã điền điểm tự động gợi ý cho các tiêu chí chưa chấm của ${item.name}; thầy kiểm tra và sửa nếu cần.`);
        await loadExamPractical();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không chấp nhận được điểm tự động: ${err.message}`, true);
      }
    }

    async function examPracticalAutosave() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng yêu cầu tự sao lưu thực hành mẫu cả lớp"); return; }
      try {
        const data = await examApi("/api/exam/practical-autosave", {});
        examSetStatus(`Đã yêu cầu tự sao lưu thực hành ngay (${data.sent || 0} máy nhận lệnh).`);
      } catch (err) {
        examSetStatus(`Không yêu cầu tự sao lưu được: ${err.message}`, true);
      }
    }

    async function examPracticalAutosaveOne(machineId) {
      if (examIsDemo()) { examDemoStatus(`Đã mô phỏng tự sao lưu thực hành mẫu máy ${machineId}`); return; }
      try {
        const data = await examApi("/api/exam/practical-autosave", { machine_id: machineId });
        examSetStatus(`Đã yêu cầu máy ${machineId} tự sao lưu thực hành ngay (${data.sent || 0} máy nhận lệnh).`);
      } catch (err) {
        examSetStatus(`Không yêu cầu tự sao lưu được: ${err.message}`, true);
      }
    }

    // ---------- Sẵn sàng + phát đề ----------
    function examReadinessProblems() {
      const problems = [];
      const sel = document.getElementById("exam-select");
      if (!sel || !sel.value) problems.push("Chưa chọn bộ đề đã lưu ở tab Ra đề & Ngân hàng.");
      if (!document.getElementById("exam-class").value.trim()) problems.push("Chưa nhập tên lớp.");
      const duration = parseInt(document.getElementById("exam-duration").value, 10);
      if (!(duration >= 1 && duration <= 600)) problems.push("Thời gian làm bài phải từ 1 đến 600 phút.");
      if (!examState.roster.length) problems.push("Chưa có danh sách lớp ở tab Ca thi.");
      const onlineById = new Map(examOnlineStations().map(s => [s.machineId, s]));
      const seenMachines = new Set(), seenStudents = new Set();
      for (const student of examState.roster) {
        if (seenStudents.has(student.student_id)) problems.push(`Mã học sinh ${student.student_id} bị trùng.`);
        seenStudents.add(student.student_id);
        if ((student.attendance_status||"present")!=="present") continue;
        if (!student.machine_id) {
          problems.push(`${student.name} chưa được gán máy.`);
          continue;
        }
        if (seenMachines.has(student.machine_id)) problems.push(`Máy ${student.machine_id} gán cho hai học sinh.`);
        seenMachines.add(student.machine_id);
        const station = onlineById.get(student.machine_id);
        if (!station) problems.push(`Máy ${student.machine_id} của ${student.name} đang ngoại tuyến.`);
        else if (station.exam_cap === false || station.exam_supported === false) {
          problems.push(`Máy ${student.machine_id} của ${student.name} còn bản cũ chưa hỗ trợ kiểm tra, cần cập nhật máy học sinh.`);
        }
      }
      if (examState.session && ["running","paused","closing"].includes(examState.session.state)) {
        problems.push("Phòng đang có ca chạy/chưa thu xong; thầy kết thúc ca đó trước khi phát ca mới. Ca đã thu được lưu riêng, không bị ghi đè.");
      }
      problems.push(...examPracticalProblems());
      return problems;
    }

    function examChecksHtml(checks) {
      const icons = { ok: "✓", warn: "!", fail: "✗" };
      const colors = { ok: "#15803d", warn: "#b45309", fail: "#b91c1c" };
      return (checks || []).map(c =>
        `<div style="color:${colors[c.status] || "#334155"}"><strong>${icons[c.status] || "?"} ${escapeHtml(c.label)}</strong> — ${escapeHtml(c.detail)}</div>`
      ).join("");
    }

    // Sẵn sàng chi tiết từng máy: máy chủ dò thật từng máy đợt 2
    // (phiên bản, WebView2, đồng hồ, khóa, danh tính, nhận đề/ảnh) rồi
    // trả từng mục đạt/lưu ý/chưa đạt kèm lí do. Mục ✗ chặn phát đề.
    async function examCheckReadiness() {
      if (examIsDemo()) {
        activateDemoExam(); renderExamRoster();
        const box=document.getElementById("exam-readiness");
        if(box) box.innerHTML=`<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>[Demo] Chi tiết từng máy: 10/10 máy mẫu sẵn sàng</strong> — kết nối, phiên bản 1.12.10, nhận đề/ảnh, khóa Internet/USB, danh tính và đồng hồ đều đạt; 1 vắng, 1 miễn thi giữ dòng.</div>`;
        examDemoStatus("Kiểm tra sẵn sàng mẫu đạt"); return true;
      }
      await loadExamStatus(true);
      renderExamRoster();
      const problems = examReadinessProblems();
      const box = document.getElementById("exam-readiness");
      const sel = document.getElementById("exam-select");
      const roster = examState.roster.filter(st => st.machine_id && (st.attendance_status||"present")==="present");
      let data = null;
      if (sel && sel.value && roster.length && liveMode && !forceDemoPreview) {
        if (box) box.innerHTML = `<div class="panel-note">Đang dò từng máy (kết nối, phiên bản, nhận đề/ảnh, khóa, danh tính, đồng hồ)...</div>`;
        try {
          data = await examApi("/api/exam/readiness", {
            exam_id: sel.value,
            roster: roster.map(st => ({ student_id: st.student_id, name: st.name, machine_id: st.machine_id })),
            practical: examPracticalConfig(),
          });
        } catch (err) {
          if (box) box.innerHTML = `<div style="color:#b91c1c;font-weight:700">Không dò được sẵn sàng: ${escapeHtml(err.message)}</div>`;
          return false;
        }
      }
      const failStudents = data ? data.students.filter(st => !st.ready) : [];
      const warnStudents = data ? data.students.filter(st => (st.checks || []).some(c => c.status === "warn")) : [];
      const ready = problems.length === 0 && (!data || data.ready);
      if (box) {
        let html = "";
        if (problems.length) {
          html += `<div style="border:1px solid #fcd34d;background:#fffbeb;border-radius:.7rem;padding:.5rem .65rem;color:#92400e"><strong>Chưa sẵn sàng:</strong><ul style="margin:.3rem 0 0 1.1rem">${problems.map(p => `<li>${escapeHtml(p)}</li>`).join("")}</ul></div>`;
        }
        if (data) {
          html += `<div style="border:1px solid ${failStudents.length ? "#fca5a5" : "#86efac"};background:${failStudents.length ? "#fef2f2" : "#f0fdf4"};border-radius:.7rem;padding:.5rem .65rem;margin-top:.35rem;color:${failStudents.length ? "#991b1b" : "#14532d"}">` +
            `<strong>Chi tiết từng máy: ${data.students.length - failStudents.length}/${data.students.length} sẵn sàng</strong>` +
            (failStudents.length ? ` — ${failStudents.length} máy chưa đạt, lí do ở mục ✗ bên dưới.` : (warnStudents.length ? ` — ${warnStudents.length} máy có lưu ý màu vàng, vẫn phát được.` : " — mọi mục đều đạt.")) +
            data.students.map(st =>
              `<details style="margin-top:.3rem" ${st.ready ? "" : "open"}><summary>${escapeHtml(st.name)} — máy ${escapeHtml(st.machine_id)} ${st.ready ? "✓ sẵn sàng" : "✗ chưa đạt"}</summary>${examChecksHtml(st.checks)}</details>`
            ).join("") + `</div>`;
        } else if (!problems.length) {
          html += `<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>Sẵn sàng phát đề:</strong> ${examState.roster.length} học sinh, mọi máy được gán đang trực tuyến.</div>`;
        }
        box.innerHTML = html;
      }
      return ready;
    }

    async function examStart(waiting=false) {
      if (examIsDemo()) { const ok=await showConfirmModal({title:waiting?"Tạo ca chờ mở":"Phát đề kiểm tra",message:waiting?"Tạo ca chờ mẫu cho lớp 7A9 mẫu?":"Phát đề mẫu cho lớp 7A9 mẫu, 30 phút, khóa Internet?",confirmText:waiting?"Tạo ca chờ mở":"Phát đề"}); if(ok){examDemoStatus(waiting?"Đã mô phỏng tạo ca chờ mẫu":"Đã mô phỏng phát đề mẫu tới 10 máy mẫu"); examSwitchTab("organize");} return; }
      if (!waiting && !(await examCheckReadiness())) {
        examSetStatus("Chưa phát đề được, thầy xử lý các mục chưa sẵn sàng ở trên.", true);
        return;
      }
      const sel = document.getElementById("exam-select");
      const exam = examState.exams.find(e => e.id === sel.value);
      const className = document.getElementById("exam-class").value.trim();
      const duration = parseInt(document.getElementById("exam-duration").value, 10);
      if(waiting){
        const basic=[];
        if(!sel.value)basic.push("Chưa chọn bộ đề.");
        if(!className)basic.push("Chưa nhập tên lớp.");
        if(!examState.roster.length)basic.push("Chưa có danh sách lớp.");
        if(basic.length){examSetStatus(basic.join(" "),true);return;}
      }
      const ok = await showConfirmModal({
        title: waiting ? "Tạo ca chờ mở" : "Phát đề kiểm tra",
        message: `${waiting?"Tạo ca chờ mở":"Phát đề"} “${exam ? exam.title : ""}” cho lớp ${className}: ${examState.roster.length} học sinh (${examState.roster.filter(s=>(s.attendance_status||"present")==="present").length} có mặt, ${examState.roster.filter(s=>s.attendance_status==="absent").length} vắng, ${examState.roster.filter(s=>s.attendance_status==="exempt").length} miễn thi), ${duration} phút, ` +
          (examPracticalConfig() ? `thi hỗn hợp lý thuyết ${examPracticalConfig().theory_points_milli / 1000} điểm + thực hành ${examPracticalConfig().practical_points_milli / 1000} điểm, ` : "") +
          `${document.getElementById("exam-lock-internet").checked ? "khóa Internet, " : "không khóa Internet, "}` +
          `${document.getElementById("exam-show-score").checked ? "hiện điểm sau khi nộp" : "không hiện điểm cho học sinh"}. ` +
          `Danh sách lớp và gán máy bị khóa từ lúc phát.` +
          " Ca trước được lưu riêng theo mã ca, không bị ghi đè.",
        confirmText: waiting ? "Tạo ca chờ mở" : "Phát đề",
        cancelText: "Hủy",
      });
      if (!ok) return;
      try {
        const data = await examApi("/api/exam/start", {
          exam_id: sel.value,
          class_name: className,
          duration_mins: duration,
          show_score: document.getElementById("exam-show-score").checked,
          lock_internet: document.getElementById("exam-lock-internet").checked,
          practical: examPracticalConfig(), waiting,
          roster: examState.roster.map(s => ({
            student_id: s.student_id, name: s.name, machine_id: (s.attendance_status||"present")==="present"?s.machine_id:"", attendance_status:s.attendance_status||"present",
          })),
        });
        const notReady = Array.isArray(data.not_ready) ? data.not_ready : [];
        examSetStatus(waiting ? `Đã tạo ca chờ mở cho lớp ${className}. Thầy sang tab Tổ chức & Thu bài mở phòng chờ khi lớp vào phòng máy.` : `Đã phát đề cho lớp ${className}${data.sent !== undefined ? ` (${data.sent} máy nhận đề)` : ""}.` +
          (notReady.length ? ` Máy chưa nhận được: ${notReady.join(", ")} — máy kết nối lại sẽ tự nhận đề và bài làm cũ.` : ""),
          !!notReady.length);
        addLog("info", ` Đã ${waiting ? "tạo ca chờ mở" : "phát đề"} kiểm tra lớp ${className} (${examState.roster.length} học sinh, ${duration} phút)`);
        await loadExamStatus(); await loadExamSessions(); examSwitchTab("organize");
      } catch (err) {
        examSetStatus(`Không ${waiting?"tạo được ca chờ mở":"phát được đề"}: ${err.message}`, true);
      }
    }

    async function loadExamSessions(){
      if(examIsDemo()){activateDemoExam();renderDemoExamLists();examDemoStatus("Đã làm mới danh sách ca mẫu");return;}
      try{
        const data=await examApi("/api/exam/sessions"); examState.sessions=Array.isArray(data.sessions)?data.sessions:[];
        examGuardSessions = examState.sessions;
        renderExamGuardStrip();
        applyExamGuardUI();
        const sel=document.getElementById("exam-session-select"); if(!sel)return;
        const labels={waiting:"Chờ mở/phòng chờ",running:"Đang làm",paused:"Tạm dừng",expired:"Hết giờ/chờ thu",closing:"Đang thu",finished:"Đã thu/chờ chấm hoặc hoàn tất"};
        sel.innerHTML=examState.sessions.length?examState.sessions.map(x=>`<option value="${escapeHtml(x.id)}"${x.active?" selected":""}>${escapeHtml(x.class_name)} · ${escapeHtml(x.title||"")} · ${labels[x.state]||escapeHtml(x.state)} · ${x.submitted}/${x.roster_count} nộp${x.absent?` · ${x.absent} vắng`:""}${x.exempt?` · ${x.exempt} miễn thi`:""}${x.pending_essay?` · chờ chấm ${x.pending_essay}`:""}${x.active?" · đang chọn":""}</option>`).join(""):`<option value="">Chưa có ca thi nào đã lưu</option>`;
      }catch(err){examSetStatus(`Không tải được danh sách ca thi: ${err.message}`,true);}
    }
    async function examSelectSession(startWaiting=false){
      if(examIsDemo()){activateDemoExam();examDemoStatus(startWaiting?"Đã mô phỏng mở ca chờ mẫu và phát đề mẫu":"Đã chọn ca mẫu để xem/chấm");examSwitchTab(startWaiting?"organize":"grading");return;}
      const sel=document.getElementById("exam-session-select"); if(!sel||!sel.value){examSetStatus("Chưa chọn ca thi đã lưu.",true);return;}
      try{
        const data=await examApi("/api/exam/session-select",{session_id:sel.value,start_waiting:!!startWaiting});
        examSetStatus(data.started?`Đã mở ca chờ và phát đề (${data.sent||0} máy nhận đề)${(data.not_ready||[]).length?`; máy chưa nhận: ${data.not_ready.join(", ")}`:""}.`:"Đã chọn ca thi để xem/chấm hoặc mở phòng chờ ở tab Tổ chức & Thu bài. Ca khác vẫn được lưu riêng.");
        await loadExamStatus(); await loadExamSessions(); await loadExamEssay(); await loadExamPractical(); examSwitchTab(startWaiting ? "organize" : (examState.session && ["waiting","running","paused","expired","closing"].includes(examState.session.state) ? "organize" : "grading"));
      }catch(err){examSetStatus(`Không chọn/mở được ca thi: ${err.message}`,true);}
    }
    async function examDeleteSession(){
      if(examIsDemo()){const ok=await showConfirmModal({title:"Xóa ca đã lưu",message:"Xóa ca mẫu đã chọn?",confirmText:"Xóa ca",danger:true}); if(ok)examDemoStatus("Đã mô phỏng xóa ca mẫu"); return;}
      const sel=document.getElementById("exam-session-select"); if(!sel||!sel.value){examSetStatus("Chưa chọn ca thi đã lưu để xóa.",true);return;}
      const chosen=(examState.sessions||[]).find(x=>x.id===sel.value);
      const ok=await showConfirmModal({title:"Xóa ca đã lưu",message:`Xóa ca lớp ${chosen?chosen.class_name:""} khỏi danh sách và đĩa? Chỉ xóa được ca chờ mở đã đóng phòng chờ hoặc ca đã kết thúc. Thầy nên tải gói phúc khảo/bảng điểm sao lưu trước khi xóa ca đã kết thúc.`,confirmText:"Xóa ca",cancelText:"Hủy"});
      if(!ok)return;
      try{ await examApi("/api/exam/session-delete",{session_id:sel.value}); examSetStatus("Đã xóa ca đã lưu."); await loadExamStatus(); await loadExamSessions(); }
      catch(err){examSetStatus(`Không xóa được ca: ${err.message}`,true);}
    }
    // ---------- Phòng chờ kiểu B ----------
    async function examLobbyOpen() {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng mở phòng chờ mẫu");return;}
      if (!examRequireLive()) return;
      try {
        const data = await examApi("/api/exam/lobby-open", {});
        const unsupported = Array.isArray(data.unsupported) ? data.unsupported : [];
        examSetStatus(`Đã mở phòng chờ trên ${data.sent || 0} máy. Học sinh tự chọn mã/tên, xác nhận họ tên + lớp + số máy rồi chờ thầy bắt đầu ca.` +
          (unsupported.length ? ` Máy bản cũ chưa hiện được phòng chờ: ${unsupported.join(", ")} — thầy cập nhật máy học sinh lên v1.9.0, hoặc gán máy + bấm Xác nhận thay cho các em ngồi máy đó.` : ""),
          !!unsupported.length);
        await loadExamStatus(); await loadExamSessions();
      } catch (err) {
        examSetStatus(`Không mở được phòng chờ: ${err.message}`, true);
      }
    }
    async function examLobbyClose() {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng đóng phòng chờ mẫu");return;}
      if (!examRequireLive()) return;
      const ok = await showConfirmModal({
        title: "Đóng phòng chờ",
        message: "Đóng màn chọn tên trên máy học sinh? Gắn máy và xác nhận danh tính đã có vẫn giữ nguyên, thầy mở lại phòng chờ vẫn tiếp tục được.",
        confirmText: "Đóng phòng chờ",
        cancelText: "Hủy",
      });
      if (!ok) return;
      try {
        const data = await examApi("/api/exam/lobby-close", {});
        examSetStatus(`Đã đóng phòng chờ trên ${data.sent || 0} máy.`);
        await loadExamStatus(); await loadExamSessions();
      } catch (err) {
        examSetStatus(`Không đóng được phòng chờ: ${err.message}`, true);
      }
    }
    async function examLobbyStart() {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng bắt đầu ca mẫu đồng loạt");return;}
      if (!examRequireLive()) return;
      const session = examState.session;
      const sum = (session && session.summary) || {};
      const ok = await showConfirmModal({
        title: "Bắt đầu ca đồng loạt",
        message: `Phát đề đồng loạt cho ${sum.lobby_confirmed || 0}/${sum.lobby_present || 0} học sinh có mặt đã xác nhận danh tính và tính giờ ${session ? session.duration_mins : ""} phút từ lệnh này? Học sinh chưa xác nhận/chưa chọn máy sẽ bị chặn và nêu tên rõ.`,
        confirmText: "Bắt đầu ca",
        cancelText: "Hủy",
      });
      if (!ok) return;
      try {
        const data = await examApi("/api/exam/lobby-start", {});
        const notReady = Array.isArray(data.not_ready) ? data.not_ready : [];
        examSetStatus(`Đã bắt đầu ca đồng loạt (${data.sent || 0} máy nhận đề).` +
          (notReady.length ? ` Máy chưa nhận được: ${notReady.join(", ")} — máy kết nối lại sẽ tự nhận đề.` : ""),
          !!notReady.length);
        addLog("info", ` Đã bắt đầu ca kiểm tra đồng loạt từ phòng chờ (${data.sent || 0} máy nhận đề)`);
        await loadExamStatus(); await loadExamSessions();
      } catch (err) {
        examSetStatus(`Chưa bắt đầu ca được: ${err.message}`, true);
        await loadExamStatus(true);
      }
    }
    async function examLobbyAssign(studentId, idx, confirmNow) {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng thao tác phòng chờ mẫu");return;}
      if (!examRequireLive()) return;
      const sel = document.getElementById(`exam-lobby-machine-${idx}`);
      const machineId = sel ? sel.value : "";
      if (!machineId) { examSetStatus("Thầy chọn máy đích trước nhé.", true); return; }
      if (confirmNow) {
        const ok = await showConfirmModal({
          title: "Xác nhận danh tính thay học sinh",
          message: `Gán học sinh này vào máy ${machineId} và xác nhận danh tính thay em (dùng khi máy cũ/hỏng không tự xác nhận được)? Việc này ghi rõ trong nhật ký danh tính.`,
          confirmText: "Gán + xác nhận thay",
          cancelText: "Hủy",
        });
        if (!ok) return;
      }
      try {
        await examApi("/api/exam/lobby-assign", { student_id: studentId, machine_id: machineId, confirm: !!confirmNow });
        examSetStatus(confirmNow
          ? `Đã gán máy ${machineId} và xác nhận danh tính thay học sinh.`
          : `Đã gán máy ${machineId}; học sinh bấm xác nhận danh tính trên máy đó để khóa tên.`);
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không gán/chuyển máy được: ${err.message}`, true);
      }
    }
    async function examLobbyUnlock(studentId) {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng thao tác phòng chờ mẫu");return;}
      if (!examRequireLive()) return;
      try {
        await examApi("/api/exam/lobby-unlock", { student_id: studentId });
        examSetStatus("Đã mở khóa chọn nhầm; học sinh chọn lại đúng tên trên máy tốt khác được.");
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không mở khóa được: ${err.message}`, true);
      }
    }
    async function examLobbyAttendance(studentId, status) {
      if(examIsDemo()){examDemoStatus("Đã mô phỏng thao tác phòng chờ mẫu");return;}
      if (!examRequireLive()) return;
      try {
        await examApi("/api/exam/lobby-attendance", { student_id: studentId, attendance_status: status });
        examSetStatus(status === "present"
          ? "Đã đổi thành Có mặt; học sinh chọn tên trong phòng chờ được."
          : "Đã đánh dấu Vắng/Miễn thi: tên không chọn được và gắn máy đã gỡ.");
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không đổi trạng thái được: ${err.message}`, true);
        await loadExamStatus(true);
      }
    }
    function examIdentityLabel(s) {
      return {
        absent: "Vắng — không chọn được",
        exempt: "Miễn thi — không chọn được",
        unclaimed: "Chưa chọn máy",
        preassigned: "Đã gán trước, chờ xác nhận",
        teacher_assigned: "Giáo viên đã gán, chờ xác nhận",
        claimed: "Đã xác nhận danh tính",
        teacher_confirmed: "Giáo viên xác nhận thay",
      }[s.identity_status] || s.identity_status || "";
    }
    // ---------- Trạng thái ca + thao tác ----------
    async function loadExamStatus(silent = false) {
      if (examIsDemo()) { activateDemoExam(); renderExamSession(); if(!silent) examDemoStatus("Đã làm mới trạng thái ca mẫu"); return; }
      try {
        const data = await examApi("/api/exam/status");
        examState.session = data.session || null;
        examGuardActiveSession = examState.session;
        renderExamSession();
        renderExamGuardStrip();
        applyExamGuardUI();
      } catch (err) {
        if (!silent) examSetStatus(`Không đọc được trạng thái ca kiểm tra: ${err.message}`, true);
      }
    }

    function examClock(secs) {
      const s = Math.max(0, Math.floor(secs || 0));
      const mm = String(Math.floor(s / 60)).padStart(2, "0");
      const ss = String(s % 60).padStart(2, "0");
      return `${mm}:${ss}`;
    }

    function renderExamSession() {
      const summaryEl = document.getElementById("exam-session-summary");
      const box = document.getElementById("exam-students");
      if (examIsDemo() && !(examState.session && examState.session.demo)) {
        if (summaryEl) summaryEl.textContent = "Demo · dữ liệu giả: đang nạp ca mẫu.";
        if (box) box.innerHTML = "";
        renderExamSessionBanner(); renderExamSummary();
        return;
      }
      const session = examState.session;
      if (!session) {
        if (summaryEl) summaryEl.textContent = "Chưa có ca kiểm tra nào.";
        if (box) box.innerHTML = "";
        const lobbySummary = document.getElementById("exam-lobby-summary");
        if (lobbySummary) lobbySummary.textContent = "Chưa có ca chờ nào.";
        const identityLog = document.getElementById("exam-identity-log");
        if (identityLog) identityLog.innerHTML = "";
        renderExamSessionBanner(); renderExamSummary();
        ["exam-lobby-open", "exam-lobby-start", "exam-lobby-close"].forEach(id => {
          const btn = document.getElementById(id);
          if (btn) btn.disabled = true;
        });
        return;
      }
      renderExamSessionBanner(); renderExamSummary();
      const stateLabel = { waiting: session.lobby_open ? "PHÒNG CHỜ ĐANG MỞ — học sinh chọn tên/xác nhận danh tính" : "Chờ mở ca", running: "Đang làm bài", paused: "ĐANG TẠM DỪNG (ứng dụng thực hành đóng băng)", expired: "Hết giờ - đang thu bài", closing: "ĐANG THU VÀ KIỂM CHỨNG BÀI - máy vẫn giữ khóa", finished: "Đã kết thúc" }[session.state] || session.state;
      const sum = session.summary || {};
      if (summaryEl) {
        summaryEl.innerHTML =
          `${session.demo ? "<strong>[Demo] Dữ liệu giả.</strong> " : ""}<strong>${escapeHtml(session.title || "")}</strong> · Lớp ${escapeHtml(session.class_name || "")} · ${stateLabel}` +
          ` · Còn <strong>${examClock(session.remaining_secs)}</strong> / ${session.duration_mins} phút` +
          ` · Đã nộp ${sum.submitted ?? 0}/${sum.total ?? 0} · Máy sẵn sàng ${sum.ready ?? 0}/${sum.total ?? 0}` +
          (session.state === "waiting" ? ` · Danh tính đã xác nhận ${sum.lobby_confirmed ?? 0}/${sum.lobby_present ?? 0} có mặt${sum.lobby_unclaimed ? ` · ${sum.lobby_unclaimed} chưa chọn máy` : ""}` : "") +
          (sum.pending_essay ? ` · Chờ chấm ${sum.pending_essay} câu tự luận` : "") +
          (sum.violations_new ? ` · <strong style="color:#b91c1c">${sum.violations_new} vi phạm chưa xử lí (tab Tổ chức & Thu bài)</strong>` : "") +
          (session.key_changes ? ` · Đã sửa đáp án ${session.key_changes} lần (tab Tổng hợp & Phúc khảo)` : "") +
          (session.image_count ? ` · Đề có ${session.image_count} ảnh` : "") +
          (session.lock_internet ? " · Khóa Internet" : "") +
          (session.practical_enabled
            ? ` · <strong>Thi hỗn hợp</strong> lý thuyết ${session.theory_points_milli / 1000} + thực hành ${session.practical_points_milli / 1000} · thư mục Desktop\\${escapeHtml(session.practical_folder || "")} · đã thu thực hành ${sum.practical_collected ?? 0}/${sum.total ?? 0}` +
              (sum.practical_pending ? ` · chờ chấm ${sum.practical_pending} tiêu chí thực hành (tổng tạm tính)` : "")
            : "");
      }
      const lobbySummary = document.getElementById("exam-lobby-summary");
      if (lobbySummary) {
        lobbySummary.textContent = session.state !== "waiting"
          ? "Ca không ở trạng thái chờ nên không dùng phòng chờ."
          : session.lobby_open
            ? `Phòng chờ đang mở: đã xác nhận ${sum.lobby_confirmed ?? 0}/${sum.lobby_present ?? 0} học sinh có mặt.`
            : "Ca đang chờ: bấm Mở phòng chờ để học sinh tự chọn tên, hoặc gán máy trước ở bảng dưới rồi mở.";
      }
      const lobbyOpenBtn = document.getElementById("exam-lobby-open");
      if (lobbyOpenBtn) lobbyOpenBtn.disabled = !(session.state === "waiting" && !session.lobby_open);
      const lobbyStartBtn = document.getElementById("exam-lobby-start");
      if (lobbyStartBtn) lobbyStartBtn.disabled = !(session.state === "waiting" && session.lobby_open);
      const lobbyCloseBtn = document.getElementById("exam-lobby-close");
      if (lobbyCloseBtn) lobbyCloseBtn.disabled = !(session.state === "waiting" && session.lobby_open);
      const identityLog = document.getElementById("exam-identity-log");
      if (identityLog) {
        const rows = Array.isArray(session.identity_log) ? session.identity_log.slice().reverse() : [];
        identityLog.innerHTML = rows.length
          ? `<details ${session.lobby_open ? "open" : ""}><summary style="font-weight:800;cursor:pointer">Nhật ký danh tính phòng chờ (${rows.length} dòng)</summary>` +
            `<div style="max-height:180px;overflow:auto;margin-top:.3rem;border:1px solid #cde3e9;border-radius:.6rem;padding:.45rem .6rem;background:#f8fbfc">` +
            rows.map(r => `<div><span class="panel-note">${escapeHtml(r.time_text || "")}</span> ${escapeHtml(r.detail || "")}</div>`).join("") +
            `</div></details>`
          : "";
      }
      if (!box) return;
      const readinessLabel = {
        ready: "Sẵn sàng", offline: "Ngoại tuyến", unsupported: "Bản cũ chưa hỗ trợ", submitted: "Đã nộp", not_ready: "Chưa đạt (xem chi tiết)",
      };
      box.innerHTML =
        `<table style="width:100%;border-collapse:collapse;font-size:.78rem"><thead><tr>` +
        ["Học sinh", "Máy", "Sẵn sàng chi tiết", "Đã làm", "Nộp bài", "Mất tập trung / vi phạm", "Điểm tự động", "Tự luận", "Thực hành", "Thang 10", "Thao tác"].map(h =>
          `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem;white-space:nowrap">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        (session.students || []).map((s, idx) => {
          const assigned = new Set((session.students || []).map(x => x.machine_id));
          const freeMachines = examOnlineStations().filter(st => !assigned.has(st.machineId));
          const waiting = session.state === "waiting";
          const lobbyMachines = examOnlineStations().filter(st => !assigned.has(st.machineId) || st.machineId === s.machine_id);
          const lobbySelected = examState.lobbySelections[s.student_id] || s.machine_id || "";
          const lobbyHtml = waiting
            ? `<span style="display:inline-flex;gap:.25rem;flex-wrap:wrap;margin-top:.25rem">` +
              `<select onchange="examLobbyAttendance(decodeURIComponent('${encodeInlineArg(s.student_id)}'), this.value)" title="Có mặt/Vắng/Miễn thi trong phòng chờ; vắng/miễn thi không chọn tên được và gỡ gắn máy">` +
              ["present", "absent", "exempt"].map(v => `<option value="${v}"${(s.attendance_status || "present") === v ? " selected" : ""}>${{ present: "Có mặt", absent: "Vắng", exempt: "Miễn thi" }[v]}</option>`).join("") +
              `</select>` +
              ((s.attendance_status || "present") === "present"
                ? `<select id="exam-lobby-machine-${idx}" onchange="examState.lobbySelections[decodeURIComponent('${encodeInlineArg(s.student_id)}')] = this.value" title="Máy đích gán trước/chuyển máy trong phòng chờ">` +
                  `<option value="">— chọn máy —</option>` +
                  lobbyMachines.map(st => `<option value="${escapeHtml(st.machineId)}"${lobbySelected === st.machineId ? " selected" : ""}>${escapeHtml(st.machine_number ? `Máy số ${st.machine_number} (${st.machineId})` : st.machineId)}${st.exam_v4_supported === false ? " · bản cũ" : ""}</option>`).join("") +
                  `</select>` +
                  `<button class="panel-btn" onclick="examLobbyAssign(decodeURIComponent('${encodeInlineArg(s.student_id)}'), ${idx}, false)" title="Gán trước/chuyển học sinh sang máy đã chọn; học sinh xác nhận danh tính trên máy đó">${s.machine_id ? "Chuyển máy" : "Gán máy"}</button>` +
                  `<button class="panel-btn" onclick="examLobbyAssign(decodeURIComponent('${encodeInlineArg(s.student_id)}'), ${idx}, true)" title="Gán máy và xác nhận danh tính thay học sinh khi máy cũ/hỏng không tự xác nhận được; ghi nhật ký danh tính">Xác nhận thay</button>` +
                  (s.machine_id ? `<button class="panel-btn panel-btn-warn" onclick="examLobbyUnlock(decodeURIComponent('${encodeInlineArg(s.student_id)}'))" title="Mở khóa chọn nhầm: gỡ gắn máy để học sinh chọn lại tên trên máy khác">Mở khóa chọn nhầm</button>` : "")
                : "") +
              `</span>`
            : "";
          const failChecks = (s.checks || []).filter(c => c.status === "fail");
          const warnChecks = (s.checks || []).filter(c => c.status === "warn");
          const readyHtml = failChecks.length
            ? `<details><summary style="color:#b91c1c;font-weight:800">✗ ${failChecks.length} mục chưa đạt</summary>${examChecksHtml(s.checks)}</details>`
            : (warnChecks.length
              ? `<details><summary style="color:#b45309">! ${warnChecks.length} lưu ý</summary>${examChecksHtml(s.checks)}</details>`
              : `<span style="color:#15803d">✓ ${escapeHtml(readinessLabel[s.readiness] || "Sẵn sàng")}</span>`);
          const transferHtml = !s.submitted && freeMachines.length
            ? `<span style="display:inline-flex;gap:.25rem;margin-top:.25rem"><select id="exam-transfer-${escapeHtml(s.machine_id)}" onchange="examState.transferSelections[decodeURIComponent('${encodeInlineArg(s.machine_id)}')] = this.value" title="Máy trống nhận bài chuyển (giữ đề đã đảo, câu đã làm, thời gian)">${freeMachines.map(st => `<option value="${escapeHtml(st.machineId)}"${examState.transferSelections[s.machine_id] === st.machineId ? " selected" : ""}>${escapeHtml(st.machineId)}</option>`).join("")}</select>` +
              `<button class="panel-btn" onclick="examTransfer(decodeURIComponent('${encodeInlineArg(s.machine_id)}'))" title="Chuyển bài học sinh này sang máy đã chọn">Chuyển máy</button></span>`
            : "";
          return `<tr style="${s.submitted ? "background:#f0fdf4" : ""}">` +
          `<td style="padding:.2rem .4rem">${escapeHtml(s.name)}<br><span class="panel-note">${escapeHtml(s.student_id)}</span></td>` +
          `<td style="padding:.2rem .4rem">${s.machine_id ? escapeHtml(s.machine_number ? `Máy số ${s.machine_number} (${s.machine_id})` : s.machine_id) : "— chưa gắn máy —"}${s.version ? `<br><span class="panel-note">${escapeHtml(s.version)}</span>` : ""}</td>` +
          `<td style="padding:.2rem .4rem">${waiting ? `<strong style="color:${s.identity_confirmed ? "#15803d" : (s.attendance_status !== "present" ? "#991b1b" : "#92400e")}">${escapeHtml(examIdentityLabel(s))}</strong>${s.online ? "" : (s.machine_id ? `<br><span style="color:#b91c1c">Máy đang ngoại tuyến</span>` : "")}${s.machine_id && s.exam_v4_cap === false && s.online ? `<br><span style="color:#b45309">Máy bản cũ chưa hiện phòng chờ</span>` : ""}` : readyHtml}</td>` +
          `<td style="padding:.2rem .4rem">${s.answered}/${s.total_questions}</td>` +
          `<td style="padding:.2rem .4rem">${s.submitted ? "Đã nộp" : (s.collect_requested ? "Đang thu…" : "Chưa nộp")}</td>` +
          `<td style="padding:.2rem .4rem">${s.seq ? `${s.focus || 0} lần` : "—"}` +
            (s.violations_total ? `<br><span style="color:${s.violations_new ? "#b91c1c" : "#475569"};font-weight:${s.violations_new ? "800" : "400"}">${s.violations_new}/${s.violations_total} vi phạm chưa xử lí</span>` : "") + `</td>` +
          `<td style="padding:.2rem .4rem">${((s.auto_milli || 0) / 1000)}</td>` +
          `<td style="padding:.2rem .4rem">${((s.essay_milli || 0) / 1000)}${s.pending_essay ? `<br><span class="panel-note">chờ chấm ${s.pending_essay} câu</span>` : ""}</td>` +
          `<td style="padding:.2rem .4rem">${session.practical_enabled
            ? `${escapeHtml(examPracticalStatusLabel(s.practical_status))}<br>${s.practical_files || 0} file · tự động ${(s.practical_auto_milli || 0) / 1000} · giáo viên ${s.practical_manual_milli === null || s.practical_manual_milli === undefined ? "chưa đủ" : s.practical_manual_milli / 1000} · tính ${(s.practical_final_milli || 0) / 1000}${s.practical_pending ? `<br><span class="panel-note">chờ chấm ${s.practical_pending} tiêu chí, tổng tạm tính</span>` : ""}${s.practical_missing && s.practical_missing.length ? `<br><span style="color:#b91c1c;font-weight:800">Thiếu: ${s.practical_missing.map(escapeHtml).join(", ")}</span>` : ""}${s.practical_message ? `<br><span class="panel-note">${escapeHtml(s.practical_message)}</span>` : ""}${s.practical_warning ? `<br><span style="color:#b45309;font-weight:800">${escapeHtml(s.practical_warning)}</span>` : ""}${s.practical_inconclusive_checks ? `<br><span style="color:#b45309;font-weight:800">${s.practical_inconclusive_checks} kiểm tra không kết luận được — chấm tay</span>` : ""}`
            : "—"}</td>` +
          `<td style="padding:.2rem .4rem;font-weight:800">${Number(s.score10 || 0).toFixed(2)}</td>` +
          `<td style="padding:.2rem .4rem">` +
          (waiting ? lobbyHtml :
          (s.submitted
            ? `<button class="panel-btn" onclick="examReopen(decodeURIComponent('${encodeInlineArg(s.machine_id)}'))" title="Mở lại bài đã nộp để học sinh sửa và nộp lại">Mở lại</button>`
            : `<button class="panel-btn" onclick="examCollectOne(decodeURIComponent('${encodeInlineArg(s.machine_id)}'))" title="Yêu cầu máy này niêm phong và gửi bài về ngay">Thu bài</button>`) +
          ` <button class="panel-btn" onclick="examAppeal(decodeURIComponent('${encodeInlineArg(s.machine_id)}'))" title="Phiếu phúc khảo in được: đề, bài làm, đáp án, điểm, lịch sử sửa đáp án và vi phạm">Phiếu phúc khảo</button>` +
          transferHtml) +
          `</td></tr>`;
        }).join("") +
        `</tbody></table>`;
    }

    async function examAction(path, body, doneText) {
      if (!examRequireLive()) return false;
      try {
        await examApi(path, body);
        examSetStatus(doneText);
        await loadExamStatus();
        return true;
      } catch (err) {
        examSetStatus(`Không thực hiện được: ${err.message}`, true);
        return false;
      }
    }

    async function examExtend() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng gia hạn ca mẫu thêm 5 phút"); return; }
      const mins = parseInt(document.getElementById("exam-extend-mins").value, 10);
      if (!(mins >= 1 && mins <= 600)) { examSetStatus("Số phút gia hạn phải từ 1 đến 600.", true); return; }
      if (await examAction("/api/exam/extend", { mins }, `Đã gia hạn thêm ${mins} phút cho cả lớp.`)) {
        addLog("info", ` Đã gia hạn ca kiểm tra thêm ${mins} phút`);
      }
    }

    async function examCollectAll() {
      if (examIsDemo()) { const ok=await showConfirmModal({title:"Thu cả lớp",message:"Yêu cầu mọi máy mẫu chưa nộp niêm phong và gửi bài mẫu về ngay?",confirmText:"Thu cả lớp",danger:true}); if(ok)examDemoStatus("Đã mô phỏng thu cả lớp mẫu, 10/10 bài mẫu đã về"); return; }
      const ok = await showConfirmModal({
        title: "Thu bài cả lớp",
        message: "Yêu cầu mọi máy chưa nộp niêm phong và gửi bài về ngay? Học sinh không sửa bài được nữa sau khi máy niêm phong (thầy mở lại từng em nếu cần).",
        confirmText: "Thu cả lớp",
        cancelText: "Hủy",
      });
      if (ok) await examAction("/api/exam/collect", {}, "Đã gửi yêu cầu thu bài cả lớp.");
    }

    async function examFinish() {
      if (examIsDemo()) { const ok=await showConfirmModal({title:"Kết thúc ca kiểm tra",message:"Kết thúc ca mẫu? Bài mẫu niêm phong gửi chậm vẫn được nhận.",confirmText:"Kết thúc ca",danger:true}); if(ok)examDemoStatus("Đã mô phỏng kết thúc ca mẫu"); return; }
      if (!examRequireLive()) return;
      const closing = examState.session && examState.session.state === "closing";
      const ok = await showConfirmModal({
        title: closing ? "Ép kết thúc khi chưa thu đủ" : "Kết thúc ca kiểm tra",
        message: closing
          ? "Ca đang thu và kiểm chứng bài, máy học sinh vẫn giữ khóa Internet/USB/ứng dụng. Chỉ ép kết thúc khi máy hỏng/mất kết nối và thầy chấp nhận bài chưa thu đủ vẫn nằm trên máy học sinh. Tiếp tục ép kết thúc?"
          : "Kết thúc ca kiểm tra? Hệ thống sẽ thu và kiểm chứng đủ bài trước, chỉ mở khóa Internet/USB/ứng dụng khi từng máy đã thu đủ. Nếu còn máy chưa thu đủ, ca chuyển sang Đang thu và kiểm chứng bài.",
        confirmText: closing ? "Ép kết thúc" : "Thu đủ rồi kết thúc",
        cancelText: "Hủy",
        danger: true,
      });
      if (!ok) return;
      try {
        const data = await examApi("/api/exam/finish", { force: !!closing });
        examSetStatus(data.message || (data.finished ? "Đã kết thúc ca kiểm tra." : "Đang thu và kiểm chứng bài."), !data.finished);
        addLog("info", data.finished ? " Đã kết thúc ca kiểm tra" : ` Đang thu/kiểm chứng bài của ${data.pending || 0} học sinh trước khi mở khóa`);
        await loadExamStatus();
        await loadExamEssay();
        await loadExamPractical();
      } catch (err) {
        examSetStatus(`Không kết thúc được ca: ${err.message}`, true);
      }
    }

    function examCollectOne(machineId) {
      if (examIsDemo()) { examDemoStatus(`Đã mô phỏng thu bài mẫu máy ${machineId}`); return; }
      examAction("/api/exam/collect", { machine_id: machineId }, `Đã yêu cầu thu bài máy ${machineId}.`);
    }

    async function examReopen(machineId) {
      if (examIsDemo()) { const ok=await showConfirmModal({title:"Mở lại bài đã nộp",message:`Mở lại bài mẫu máy ${machineId} để học sinh mẫu sửa và nộp lại? Điểm chấm tay mẫu cũ sẽ bị xóa.`,confirmText:"Mở lại bài"}); if(ok)examDemoStatus(`Đã mô phỏng mở lại bài mẫu máy ${machineId}`); return; }
      const ok = await showConfirmModal({
        title: "Mở lại bài đã nộp",
        message: `Mở lại bài của máy ${machineId} để học sinh sửa và nộp lại? Điểm chấm tay tự luận/thực hành cũ sẽ bị xóa để chấm lại bản nộp mới. Ca đã hết giờ/kết thúc sẽ chạy lại với tối thiểu 5 phút.`,
        confirmText: "Mở lại",
        cancelText: "Hủy",
      });
      if (ok) await examAction("/api/exam/reopen", { machine_id: machineId }, `Đã mở lại bài máy ${machineId}.`);
    }

    async function examExport(kind) {
      if (examIsDemo()) { examDemoStatus(`Không xuất bảng điểm ${String(kind).toUpperCase()} thật trong Demo; bảng điểm mẫu hiện ở tab Tổng hợp`); return; }
      if (!examRequireLive()) return;
      try {
        const res = await fetch(`${API_BASE}/api/exam/export.${kind}`, {
          cache: "no-store", headers: authHeaders(),
        });
        if (!res.ok) {
          let detail = `HTTP ${res.status}`;
          try { detail = (await res.json()).error || detail; } catch (e) {}
          throw new Error(detail);
        }
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = `diem-kiem-tra.${kind}`;
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 4000);
        examSetStatus(`Đã xuất bảng điểm ${kind.toUpperCase()}.`);
      } catch (err) {
        examSetStatus(`Không xuất được bảng điểm: ${err.message}`, true);
      }
    }

    // ---------- Đợt 2: tạm dừng/chuyển máy/phúc khảo/vi phạm/sửa đáp án/thống kê ----------
    async function examPause() {
      if (examIsDemo()) { const ok=await showConfirmModal({title:"Tạm dừng ca kiểm tra",message:"Tạm dừng ca mẫu, đóng băng đồng hồ và ứng dụng thực hành mẫu?",confirmText:"Tạm dừng ca"}); if(ok)examDemoStatus("Đã mô phỏng tạm dừng ca mẫu"); return; }
      const ok = await showConfirmModal({
        title: "Tạm dừng ca kiểm tra",
        message: "Tạm dừng cả ca? Đồng hồ đóng băng, máy học sinh khóa nhập liệu và hiện thông báo chờ; bài đã làm giữ nguyên. Bấm Tiếp tục ca để làm tiếp.",
        confirmText: "Tạm dừng ca",
        cancelText: "Hủy",
      });
      if (ok) await examAction("/api/exam/pause", {}, "Đã tạm dừng ca kiểm tra và đóng băng ứng dụng thực hành đang mở. Bấm Tiếp tục ca khi sẵn sàng.");
    }

    async function examResume() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng tiếp tục ca mẫu"); return; }
      await examAction("/api/exam/resume", {}, "Đã tiếp tục ca kiểm tra.");
    }

    async function examProbeSession() {
      if (examIsDemo()) { examDemoStatus("Dò sẵn sàng mẫu: 10/10 máy mẫu đạt kết nối, phiên bản, nhận đề/ảnh, khóa, danh tính, đồng hồ"); return; }
      if (!examRequireLive()) return;
      examSetStatus("Đang dò sẵn sàng chi tiết từng máy...");
      try {
        const data = await examApi("/api/exam/probe-session", {});
        examState.session = data.session || null;
        renderExamSession();
        examSetStatus("Đã cập nhật sẵn sàng chi tiết từng máy (cột Sẵn sàng chi tiết).");
      } catch (err) {
        examSetStatus(`Không dò được máy: ${err.message}`, true);
      }
    }

    async function examTransfer(fromMachineId) {
      if (examIsDemo()) { examDemoStatus(`Đã mô phỏng chuyển bài mẫu từ ${fromMachineId} sang máy mẫu trống, giữ đề đã đảo và thời gian`); return; }
      const select = document.getElementById(`exam-transfer-${fromMachineId}`);
      if (!select || !select.value) { examSetStatus("Chưa chọn máy đích trống để chuyển bài.", true); return; }
      const toMachineId = select.value;
      const ok = await showConfirmModal({
        title: "Chuyển bài sang máy khác",
        message: `Chuyển bài từ máy ${fromMachineId} sang máy ${toMachineId}? Hệ thống thu và kiểm chứng phần sửa mới nhất ở máy cũ trước, đủ mới chốt chuyển; học sinh giữ nguyên đề đã đảo, câu đã làm và thời gian còn lại.`,
        confirmText: "Thu đủ rồi chuyển",
        cancelText: "Hủy",
      });
      if (!ok) return;
      examSetStatus(`Đang thu và kiểm chứng bài mới nhất từ máy ${fromMachineId} trước khi chuyển...`);
      try {
        const data = await examApi("/api/exam/transfer", {
          from_machine_id: fromMachineId,
          to_machine_id: toMachineId,
          reason: "Chuyển máy theo quyết định của giáo viên",
          force: false,
        });
        examSetStatus(`Đã chuyển bài của ${data.student_name || "học sinh"} sang máy ${toMachineId}.` +
          (data.not_ready && data.not_ready.length ? ` Máy chưa nhận được đề: ${data.not_ready.join(", ")} — kiểm tra máy đích trực tuyến/phiên bản.` : ""),
          !!(data.not_ready && data.not_ready.length));
        await loadExamStatus();
      } catch (err) {
        const force = await showConfirmModal({
          title: "Chưa thu đủ bài từ máy cũ",
          message: `${err.message}\n\nChỉ chuyển cưỡng bức khi máy cũ hỏng và thầy chấp nhận khôi phục tới lần tự sao lưu cuối, phần sửa sau đó có thể mất.`,
          confirmText: "Chuyển cưỡng bức",
          cancelText: "Giữ máy cũ",
          danger: true,
        });
        if (!force) {
          examSetStatus(`Chưa chuyển bài: ${err.message}`, true);
          await loadExamStatus();
          return;
        }
        try {
          const data = await examApi("/api/exam/transfer", {
            from_machine_id: fromMachineId,
            to_machine_id: toMachineId,
            reason: "Chuyển cưỡng bức vì máy cũ hỏng/chưa thu đủ",
            force: true,
          });
          examSetStatus(`Đã chuyển cưỡng bức bài của ${data.student_name || "học sinh"} sang máy ${toMachineId}; chỉ khôi phục tới lần sao lưu cuối.`, true);
          await loadExamStatus();
        } catch (forceErr) {
          examSetStatus(`Không chuyển cưỡng bức được bài: ${forceErr.message}`, true);
        }
      }
    }

    async function examAppeal(machineId) {
      if (examIsDemo()) { examDemoStatus(`Không mở phiếu phúc khảo thật trong Demo; phiếu mẫu máy ${machineId} gồm đề, bài làm, đáp án, điểm và lịch sử sửa đáp án`); return; }
      if (!examRequireLive()) return;
      try {
        const res = await fetch(`${API_BASE}/api/exam/appeal`, {
          method: "POST",
          cache: "no-store",
          headers: authHeaders({ "Content-Type": "application/json" }),
          body: JSON.stringify({ machine_id: machineId }),
        });
        if (!res.ok) {
          let detail = `HTTP ${res.status}`;
          try { detail = (await res.json()).error || detail; } catch (e) {}
          throw new Error(detail);
        }
        const html = await res.text();
        const url = URL.createObjectURL(new Blob([html], { type: "text/html;charset=utf-8" }));
        const opened = window.open(url, "_blank");
        if (!opened) {
          const a = document.createElement("a");
          a.href = url;
          a.download = `phieu-phuc-khao-${machineId}.html`;
          document.body.appendChild(a);
          a.click();
          a.remove();
          examSetStatus(`Trình duyệt chặn cửa sổ mới nên đã tải phiếu phúc khảo máy ${machineId} về; thầy mở file rồi bấm In phiếu.`);
        } else {
          examSetStatus(`Đã mở phiếu phúc khảo máy ${machineId}; bấm nút In phiếu trong phiếu để in/lưu PDF.`);
        }
        setTimeout(() => URL.revokeObjectURL(url), 60000);
      } catch (err) {
        examSetStatus(`Không mở được phiếu phúc khảo: ${err.message}`, true);
      }
    }

    async function loadExamViolations() {
      if (examIsDemo()) { activateDemoExam(); renderExamViolations(); examDemoStatus("Đã tải nhật ký vi phạm mẫu"); return; }
      try {
        const data = await examApi("/api/exam/violations");
        examState.violations = Array.isArray(data.items) ? data.items : [];
        renderExamViolations();
      } catch (err) {
        examSetStatus(`Không tải được nhật ký vi phạm: ${err.message}`, true);
      }
    }

    function renderExamViolations() {
      const box = document.getElementById("exam-violations");
      if (!box) return;
      if (!examState.violations.length) {
        box.innerHTML = `<span class="panel-note">Chưa ghi nhận vi phạm nào trong ca này.</span>`;
        return;
      }
      const statusLabels = { new: "Chưa xử lí", reviewed: "Đã xem/nhắc nhở", confirmed: "Xác nhận vi phạm", dismissed: "Bỏ qua" };
      const severityLabels = { 1: "Nhẹ", 2: "Trung bình", 3: "Nặng" };
      box.innerHTML = examState.violations.map((v, idx) =>
        `<div style="border:1px solid ${v.status === "new" ? "#fca5a5" : "#d9ebf0"};border-radius:.7rem;padding:.5rem .65rem;margin-top:.4rem">` +
        `<strong>${escapeHtml(v.name)}</strong> (${escapeHtml(v.student_id)} · máy ${escapeHtml(v.machine_id)}) — ${escapeHtml(v.time_text)}<br>` +
        `<strong style="color:${v.severity >= 3 ? "#b91c1c" : (v.severity === 2 ? "#b45309" : "#475569")}">${escapeHtml(v.label)} · mức ${escapeHtml(severityLabels[v.severity] || v.severity)}</strong>` +
        (v.detail ? ` — ${escapeHtml(v.detail)}` : "") +
        (v.active_app || v.window_title ? `<br><span class="panel-note" style="margin-top:0">Ứng dụng/cửa sổ: ${escapeHtml([v.active_app, v.window_title].filter(Boolean).join(" — "))}</span>` : "") +
        `<div class="panel-actions" style="margin-top:.35rem">` +
        `<select id="exam-violation-status-${idx}" title="Trạng thái xử lí của giáo viên">${Object.entries(statusLabels).map(([value, label]) =>
          `<option value="${value}"${v.status === value ? " selected" : ""}>${label}</option>`).join("")}</select>` +
        `<input id="exam-violation-note-${idx}" type="text" maxlength="300" value="${escapeHtml(v.teacher_note || "")}" placeholder="Ghi chú xử lí (ví dụ: đã nhắc nhở, trừ điểm theo quy định lớp...)" style="flex:1;min-width:200px;border:1px solid #cde3e9;border-radius:.55rem;background:#f8fbfc;padding:.38rem .5rem" />` +
        `<button class="panel-btn panel-btn-primary" onclick="examHandleViolation(${idx})" title="Lưu trạng thái xử lí; không tự thay đổi điểm/bài làm">Lưu xử lí</button>` +
        `</div></div>`
      ).join("");
    }

    async function examHandleViolation(idx) {
      if (examIsDemo()) { const item0=examState.violations[idx]; if(!item0)return; item0.status=document.getElementById(`exam-violation-status-${idx}`).value; item0.teacher_note=document.getElementById(`exam-violation-note-${idx}`).value.trim(); renderExamViolations(); examDemoStatus(`Đã mô phỏng lưu xử lí vi phạm mẫu của ${item0.name}`); return; }
      const item = examState.violations[idx];
      if (!item) return;
      try {
        await examApi("/api/exam/violation-handle", {
          machine_id: item.machine_id,
          violation_id: item.id,
          status: document.getElementById(`exam-violation-status-${idx}`).value,
          note: document.getElementById(`exam-violation-note-${idx}`).value.trim(),
        });
        examSetStatus(`Đã lưu xử lí vi phạm của ${item.name}.`);
        await loadExamViolations();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không lưu được xử lí vi phạm: ${err.message}`, true);
      }
    }

    const EXAM_CORRECT_HINTS = {
      mcq: "Nhập 1 chữ cái, ví dụ: C",
      multi: "Nhập các chữ cái đáp án đúng, ví dụ: A, C",
      true_false: "Nhập Đúng/Sai từng ý theo thứ tự, ví dụ: D,S,D,S (hoặc 1,0,1,0)",
      matching: "Nhập từng cặp trái=phải, ví dụ: 1=b, 2=a, 3=c",
      fill: "Nhập đáp án từng chỗ trống ngăn bằng dấu ; đáp án thay thế ngăn bằng |, ví dụ: ROM|Read Only Memory; RAM",
      essay: "Nhập gợi ý chấm mới (không tự chấm lại điểm tự luận đã chấm tay)",
    };

    async function loadExamSessionQuestions() {
      if (examIsDemo()) { activateDemoExam(); renderExamCorrect(); examDemoStatus("Đã tải câu hỏi ca mẫu"); return; }
      try {
        const data = await examApi("/api/exam/session-questions");
        examState.sessionQuestions = Array.isArray(data.questions) ? data.questions : [];
        examState.keyHistory = Array.isArray(data.key_history) ? data.key_history : [];
        renderExamCorrect();
      } catch (err) {
        examSetStatus(`Không tải được câu hỏi của ca: ${err.message}`, true);
      }
    }

    function renderExamCorrect() {
      const box = document.getElementById("exam-correct");
      if (!box) return;
      if (!examState.sessionQuestions.length) {
        box.innerHTML = `<span class="panel-note">Chưa có ca kiểm tra nào để sửa đáp án.</span>`;
        return;
      }
      const historyHtml = examState.keyHistory.length
        ? `<div style="margin-top:.5rem"><strong>Lịch sử sửa đáp án</strong>` + examState.keyHistory.map(h =>
            `<div class="panel-note" style="margin-top:.15rem">${escapeHtml(h.time_text)} · Câu ${escapeHtml(h.qid)}: ${escapeHtml((h.old_correct || []).join(", "))} → ${escapeHtml((h.new_correct || []).join(", "))} · ${h.changed_students} học sinh thay đổi điểm · Lí do: ${escapeHtml(h.reason)}</div>`
          ).join("") + `</div>`
        : "";
      box.innerHTML =
        `<div class="panel-actions" style="margin-top:0">` +
        `<select id="exam-correct-qid" onchange="examCorrectQuestionChanged()" title="Chọn câu cần sửa đáp án" style="flex:1;min-width:260px;border:1px solid #cde3e9;border-radius:.55rem;background:#f8fbfc;padding:.4rem .55rem">` +
        examState.sessionQuestions.map((q, idx) =>
          `<option value="${escapeHtml(q.id)}">Câu ${idx + 1} · ${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)} · ${escapeHtml(String(q.text || "").slice(0, 80))}</option>`
        ).join("") + `</select></div>` +
        `<div id="exam-correct-current" class="panel-note"></div>` +
        `<div class="teacher-panel-grid">` +
        `<label>Đáp án mới<input id="exam-correct-text" type="text" maxlength="500" autocomplete="off" /></label>` +
        `<label>Lí do sửa (bắt buộc, lưu lịch sử phúc khảo)<input id="exam-correct-reason" type="text" maxlength="300" placeholder="Ví dụ: Đề in nhầm đáp án, tổ chuyên môn xác nhận" autocomplete="off" /></label>` +
        `</div>` +
        `<div class="panel-actions"><button class="panel-btn panel-btn-primary" onclick="examCorrectAnswer()" title="Áp đáp án mới và chấm lại toàn lớp, giữ điểm cũ/mới từng học sinh">Sửa đáp án và chấm lại toàn lớp</button></div>` +
        historyHtml;
      examCorrectQuestionChanged();
    }

    function examCorrectQuestionChanged() {
      const select = document.getElementById("exam-correct-qid");
      const current = document.getElementById("exam-correct-current");
      const input = document.getElementById("exam-correct-text");
      if (!select || !current || !input) return;
      const q = examState.sessionQuestions.find(item => item.id === select.value);
      if (!q) return;
      current.innerHTML = `Đáp án hiện tại: <strong>${escapeHtml(q.correct_text || (q.correct || []).join(", "))}</strong> · ${escapeHtml(EXAM_CORRECT_HINTS[q.kind] || "")}`;
      input.placeholder = EXAM_CORRECT_HINTS[q.kind] || "";
      input.value = "";
    }

    async function examCorrectAnswer() {
      if (examIsDemo()) {
        const correctText0=document.getElementById("exam-correct-text").value.trim(); const reason0=document.getElementById("exam-correct-reason").value.trim();
        if(!correctText0||!reason0){examSetStatus("[Demo] Thầy nhập đáp án mới và lí do sửa mẫu trước khi chấm lại.",true);return;}
        const ok=await showConfirmModal({title:"Sửa đáp án và chấm lại",message:`Áp đáp án mẫu “${correctText0}” và chấm lại toàn lớp mẫu?`,confirmText:"Chấm lại toàn lớp"});
        if(ok)examDemoStatus("Đã mô phỏng sửa đáp án và chấm lại lớp mẫu, giữ lịch sử điểm cũ/mới");
        return;
      }
      const qid = document.getElementById("exam-correct-qid").value;
      const correctText = document.getElementById("exam-correct-text").value.trim();
      const reason = document.getElementById("exam-correct-reason").value.trim();
      if (!correctText) { examSetStatus("Thầy nhập đáp án mới trước khi chấm lại.", true); return; }
      if (!reason) { examSetStatus("Thầy ghi lí do sửa đáp án để lưu lịch sử phúc khảo.", true); return; }
      const ok = await showConfirmModal({
        title: "Sửa đáp án và chấm lại",
        message: `Áp đáp án mới “${correctText}” và chấm lại toàn lớp? Điểm cũ/mới từng học sinh, lí do và thời điểm được giữ trong lịch sử và phiếu phúc khảo.`,
        confirmText: "Chấm lại toàn lớp",
        cancelText: "Hủy",
      });
      if (!ok) return;
      try {
        const data = await examApi("/api/exam/correct-answer", { qid, correct_text: correctText, reason });
        examSetStatus(data.message || "Đã sửa đáp án và chấm lại toàn lớp.");
        await loadExamSessionQuestions();
        await loadExamStatus(true);
        await loadExamStats();
      } catch (err) {
        examSetStatus(`Không sửa được đáp án: ${err.message}`, true);
      }
    }

    async function loadExamStats() {
      if (examIsDemo()) { activateDemoExam(); renderExamStats(); examDemoStatus("Đã tải thống kê câu hỏi mẫu"); return; }
      try {
        const data = await examApi("/api/exam/stats");
        examState.stats = data;
        renderExamStats();
      } catch (err) {
        examSetStatus(`Không tải được thống kê: ${err.message}`, true);
      }
    }

    function renderExamStats() {
      const box = document.getElementById("exam-stats");
      if (!box) return;
      const data = examState.stats;
      if (!data || !Array.isArray(data.questions) || !data.questions.length) {
        box.innerHTML = `<span class="panel-note">Chưa có dữ liệu thống kê (chưa có ca hoặc chưa học sinh nào vào bài).</span>`;
        return;
      }
      box.innerHTML =
        `<div class="panel-note">Tính trên ${data.students_counted} học sinh đã vào bài. Câu rất khó/sai nhiều và đáp án gây nhiễu mạnh được tô đỏ để thầy xem lại đề.</div>` +
        `<table style="width:100%;border-collapse:collapse;font-size:.78rem;margin-top:.35rem"><thead><tr>` +
        ["Câu", "Độ khó", "Điểm TB", "Đúng hết", "Một phần", "Sai", "Bỏ trống", "Phân bố lựa chọn / cảnh báo"].map(h =>
          `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem;white-space:nowrap">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        data.questions.map(q => {
          const danger = String(q.difficulty || "").startsWith("Rất khó") || (q.distractors || []).length;
          const dist = (q.distribution || []).map(d =>
            `<span style="${d.is_correct ? "font-weight:800;color:#14532d" : ""}">${escapeHtml(d.label)}: ${d.count}${d.is_correct ? " ✓" : ""}</span>`
          ).join(" · ");
          const warnings = [
            ...(q.distractors || []).map(d => `<div style="color:#b91c1c;font-weight:700">⚠ ${escapeHtml(d)}</div>`),
            ...(q.top_wrong_fill || []).map(w => `<div>Đáp án điền sai hay gặp: ${escapeHtml(w.text)} (${w.count})</div>`),
          ].join("");
          return `<tr style="${danger ? "background:#fef2f2" : ""}">` +
            `<td style="padding:.25rem .4rem"><strong>Câu ${q.index}</strong> · ${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)}<br><span class="panel-note" style="margin-top:0">${escapeHtml(String(q.text || "").slice(0, 120))}</span></td>` +
            `<td style="padding:.25rem .4rem;${danger ? "color:#b91c1c;font-weight:800" : ""}">${escapeHtml(q.difficulty)}</td>` +
            `<td style="padding:.25rem .4rem">${q.avg_pct}%</td>` +
            `<td style="padding:.25rem .4rem">${q.full}</td><td style="padding:.25rem .4rem">${q.partial}${q.pending ? `<br><span class="panel-note">chờ chấm ${q.pending}</span>` : ""}</td>` +
            `<td style="padding:.25rem .4rem">${q.wrong}</td><td style="padding:.25rem .4rem">${q.blank}</td>` +
            `<td style="padding:.25rem .4rem">${dist || "—"}${warnings}</td></tr>`;
        }).join("") + `</tbody></table>`;
    }

    // ---------- Chấm tự luận ----------
    async function loadExamEssay() {
      if (examIsDemo()) { activateDemoExam(); renderExamEssay(); examDemoStatus("Đã tải bài tự luận mẫu"); return; }
      try {
        const data = await examApi("/api/exam/essay-queue");
        examState.essayItems = Array.isArray(data.items) ? data.items : [];
        renderExamEssay();
      } catch (err) {
        examSetStatus(`Không tải được bài tự luận: ${err.message}`, true);
      }
    }

    function renderExamEssay() {
      const box = document.getElementById("exam-essay");
      if (!box) return;
      if (!examState.essayItems.length) {
        box.innerHTML = `<span class="panel-note">Chưa có bài tự luận nào cần chấm.</span>`;
        return;
      }
      const filter = document.getElementById("exam-essay-filter");
      if (filter) {
        const seen = [];
        for (const item of examState.essayItems) {
          if (!seen.some(q => q.qid === item.qid)) seen.push(item);
        }
        const currentFilter = filter.value;
        filter.innerHTML = `<option value="">Tất cả các câu</option>` + seen.map(item =>
          `<option value="${escapeHtml(item.qid)}">Câu ${item.question_index || ""} của cả lớp</option>`).join("");
        if (seen.some(q => q.qid === currentFilter)) filter.value = currentFilter;
      }
      const wantedQid = filter ? filter.value : "";
      box.innerHTML = examState.essayItems.map((item, idx) => ({ item, idx }))
        .filter(({ item }) => !wantedQid || item.qid === wantedQid)
        .map(({ item, idx }) => {
        const maxPoints = (item.max_milli || 0) / 1000;
        const current = examDraft(examDraftKey('essay-points', item.machine_id, item.qid),
          item.points_milli === null || item.points_milli === undefined
            ? "" : item.points_milli / 1000);
        const commentDraft = examDraft(examDraftKey('essay-comment', item.machine_id, item.qid), item.comment || "");
        return `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.5rem .65rem;margin-top:.4rem">` +
          `<strong>${escapeHtml(item.name)}</strong> (${escapeHtml(item.student_id)} · máy ${escapeHtml(item.machine_id)})` +
          `${item.submitted ? "" : " · chưa nộp"} · tối đa ${maxPoints} điểm` +
          `${item.points_milli === null || item.points_milli === undefined ? (current === "" ? " · <strong>chưa chấm</strong>" : ` · <strong>chưa lưu (nháp ${current} điểm)</strong>`) : ` · đã chấm ${item.points_milli / 1000} điểm${String(current) !== String(item.points_milli / 1000) ? ` · chưa lưu (nháp ${current} điểm)` : ""}`}<br>` +
          `<span class="panel-note" style="margin-top:0">Câu ${item.question_index || ""}: ${escapeHtml(item.question_text)}</span>` +
          (item.guide ? `<div style="background:#fff8e1;border:1px solid #f0dfae;border-radius:.55rem;padding:.4rem .55rem;margin:.3rem 0"><strong>Hướng dẫn chấm:</strong> ${escapeHtml(item.guide)}</div>` : "") +
          `<div style="white-space:pre-wrap;background:#f8fbfc;border:1px solid #e2eef2;border-radius:.55rem;padding:.45rem .55rem;margin:.35rem 0">${escapeHtml(item.answer_text || "(bỏ trống)")}</div>` +
          `<div class="panel-actions" style="margin-top:0">` +
          `<label style="flex-direction:row;align-items:center;gap:.35rem">Điểm <input id="exam-essay-points-${idx}" type="number" min="0" max="${maxPoints}" step="0.25" value="${escapeHtml(current)}" oninput="examSaveDraft(examDraftKey('essay-points', decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(item.qid)}')), this.value)" style="width:80px" title="Điểm câu tự luận, tối đa ${maxPoints}" /></label>` +
          `<input id="exam-essay-comment-${idx}" type="text" maxlength="300" value="${escapeHtml(commentDraft)}" oninput="examSaveDraft(examDraftKey('essay-comment', decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(item.qid)}')), this.value)" placeholder="Nhận xét (không bắt buộc)" style="flex:1;min-width:180px;border:1px solid #cde3e9;border-radius:.55rem;background:#f8fbfc;padding:.38rem .5rem" />` +
          `<button class="panel-btn panel-btn-primary" onclick="examSaveEssayScore(${idx})" title="Lưu điểm câu tự luận này">Lưu điểm</button>` +
          `</div></div>`;
      }).join("");
    }

    async function examSaveEssayScore(idx) {
      if (examIsDemo()) { const item0=examState.essayItems[idx]; if(!item0)return; const pts=parseFloat(document.getElementById(`exam-essay-points-${idx}`).value); if(Number.isNaN(pts)||pts<0||pts*1000>item0.max_milli){examSetStatus(`[Demo] Điểm tự luận mẫu phải từ 0 đến ${item0.max_milli/1000}.`,true);return;} item0.points_milli=Math.round(pts*1000); item0.comment=document.getElementById(`exam-essay-comment-${idx}`).value.trim(); renderExamEssay(); examDemoStatus(`Đã mô phỏng chấm ${pts} điểm tự luận mẫu của ${item0.name}`); return; }
      const item = examState.essayItems[idx];
      if (!item) return;
      const points = parseFloat(document.getElementById(`exam-essay-points-${idx}`).value);
      if (Number.isNaN(points) || points < 0 || points * 1000 > item.max_milli) {
        examSetStatus(`Điểm tự luận của ${item.name} phải từ 0 đến ${(item.max_milli || 0) / 1000}.`, true);
        return;
      }
      const comment = document.getElementById(`exam-essay-comment-${idx}`).value.trim();
      try {
        await examApi("/api/exam/essay-score", {
          machine_id: item.machine_id,
          qid: item.qid,
          points_milli: Math.round(points * 1000),
          comment,
        });
        delete examState.drafts[examDraftKey('essay-points', item.machine_id, item.qid)]; delete examState.drafts[examDraftKey('essay-comment', item.machine_id, item.qid)];
        examSetStatus(`Đã chấm ${points} điểm câu tự luận của ${item.name}.`);
        await loadExamEssay();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không lưu được điểm tự luận: ${err.message}`, true);
      }
    }


    // ---------- Đợt 3: tải gói bài/phiếu chấm, tải phiếu đã chấm lên ----------
    async function examDownloadGrading(path, filename) {
      if (examIsDemo()) { examDemoStatus(`Không tải ${filename} thật trong Demo; gói/phiếu mẫu chỉ hiện bố cục`); return; }
      try {
        const res = await fetch(`${API_BASE}/api/exam/${path}`, {
          cache: "no-store", headers: authHeaders(),
        });
        if (!res.ok) {
          let detail = `HTTP ${res.status}`;
          try { detail = (await res.json()).error || detail; } catch (e) {}
          throw new Error(detail);
        }
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = filename;
        document.body.appendChild(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 4000);
        examSetStatus(path.endsWith(".zip")
          ? "Đã tải gói bài làm ZIP kèm phiếu chấm và thư mục từng học sinh."
          : "Đã tải phiếu chấm Excel. Thầy chấm cột Điểm chấm và Nhận xét rồi tải phiếu lên tổng hợp.");
      } catch (err) {
        examSetStatus(`Không tải được gói bài/phiếu chấm: ${err.message}`, true);
      }
    }

    async function examGradingFileChosen(input) {
      if (examIsDemo()) { input.value=""; examState.gradingFileB64=""; const b=document.getElementById("exam-grading-apply"); if(b)b.classList.add("hidden"); examDemoStatus("Không đọc/tải phiếu chấm thật lên máy chủ trong Demo; bảng đối chiếu mẫu giữ nguyên"); return; }
      const file = (input.files || [])[0];
      const preview = document.getElementById("exam-grading-preview");
      const applyBtn = document.getElementById("exam-grading-apply");
      examState.gradingFileB64 = "";
      if (applyBtn) applyBtn.classList.add("hidden");
      if (!file) return;
      if (file.size > 16 * 1024 * 1024) {
        examSetStatus("Phiếu chấm Excel vượt 16 MB, thầy kiểm tra lại file.", true);
        input.value = "";
        return;
      }
      try {
        examState.gradingFileB64 = await new Promise((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result || "").split(",")[1] || "");
          reader.onerror = () => reject(new Error(`Không đọc được file ${file.name}`));
          reader.readAsDataURL(file);
        });
        const data = await examApi("/api/exam/grading-import-preview", {
          file_b64: examState.gradingFileB64,
        });
        const rows = Array.isArray(data.rows) ? data.rows : [];
        if (preview) {
          preview.innerHTML =
            `<div class="panel-note" style="margin-top:0">Đối chiếu phiếu <strong>${escapeHtml(file.name)}</strong>: ` +
            `${data.set_count || 0} mục đặt điểm mới, ${data.clear_count || 0} mục xóa điểm, ` +
            `${data.keep_count || 0} mục để trống giữ nguyên điểm cũ; ${data.changed || 0} mục thay đổi so với app. ` +
            `Quy tắc: <strong>để trống = giữ nguyên</strong>, <strong>nhập - = xóa điểm đã chấm</strong>. ` +
            `Kiểm tra bảng dưới rồi bấm <strong>Tải phiếu lên tổng hợp</strong>.</div>` +
            ((data.clear_count || 0) > 0
              ? `<label style="display:flex;gap:.45rem;align-items:flex-start;margin:.45rem 0;color:#b91c1c;font-weight:700">` +
                `<input id="exam-grading-confirm-clear" type="checkbox" onchange="examGradingClearConfirmChanged()" />` +
                `<span>Thầy xác nhận xóa ${data.clear_count} mục điểm đã chấm ghi dấu - trong phiếu; các mục này trở lại chờ chấm.</span></label>`
              : "") +
            (rows.length
              ? `<div style="overflow-x:auto"><table style="border-collapse:collapse;width:100%;font-size:.86rem">` +
                `<thead><tr><th style="text-align:left;padding:.25rem .4rem">Học sinh</th><th style="text-align:left;padding:.25rem .4rem">Mục</th>` +
                `<th style="padding:.25rem .4rem">Điểm cũ</th><th style="padding:.25rem .4rem">Điểm mới</th>` +
                `<th style="padding:.25rem .4rem">Thang 10 sau tổng hợp</th><th style="text-align:left;padding:.25rem .4rem">Nhận xét</th></tr></thead><tbody>` +
                rows.map(r => `<tr><td style="padding:.25rem .4rem">${escapeHtml(r.name)} (${escapeHtml(r.student_id)})</td>` +
                  `<td style="padding:.25rem .4rem">${escapeHtml(r.kind)} ${escapeHtml(r.item_id)}</td>` +
                  `<td style="padding:.25rem .4rem;text-align:center">${r.old_milli === null || r.old_milli === undefined ? "chưa chấm" : r.old_milli / 1000}</td>` +
                  `<td style="padding:.25rem .4rem;text-align:center"><strong>${r.action === "clear" ? "Xóa điểm" : (r.action === "keep" ? "Giữ nguyên" : (r.new_milli || 0) / 1000)}</strong></td>` +
                  `<td style="padding:.25rem .4rem;text-align:center">${r.score10_after ?? "—"}</td>` +
                  `<td style="padding:.25rem .4rem">${escapeHtml(r.comment || "")}</td></tr>`).join("") +
                `</tbody></table></div>`
              : `<div class="panel-note">Phiếu chưa có mục chấm tay nào.</div>`);
        }
        if (applyBtn && ((data.set_count || 0) + (data.clear_count || 0) > 0)) {
          applyBtn.classList.remove("hidden");
          applyBtn.disabled = (data.clear_count || 0) > 0;
          applyBtn.title = (data.clear_count || 0) > 0
            ? "Tích xác nhận xóa điểm ở bảng đối chiếu trước khi tổng hợp"
            : "Tổng hợp điểm tự luận/thực hành từ phiếu đã xem trước vào bảng điểm thang 10";
        }
        examSetStatus("Đã đối chiếu phiếu chấm, chưa áp dụng. Thầy kiểm tra rồi bấm Tải phiếu lên tổng hợp.");
      } catch (err) {
        if (preview) preview.innerHTML = "";
        examSetStatus(`Phiếu chấm chưa tổng hợp được: ${err.message}`, true);
      }
    }

    function examGradingClearConfirmChanged() {
      const box = document.getElementById("exam-grading-confirm-clear");
      const applyBtn = document.getElementById("exam-grading-apply");
      if (applyBtn) applyBtn.disabled = !(box && box.checked);
    }

    async function examGradingApply() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng tổng hợp phiếu chấm mẫu vào bảng điểm thang 10"); return; }
      if (!examState.gradingFileB64) {
        examSetStatus("Thầy chọn phiếu chấm Excel và xem đối chiếu trước đã nhé.", true);
        return;
      }
      try {
        const confirmBox = document.getElementById("exam-grading-confirm-clear");
        const data = await examApi("/api/exam/grading-import", {
          file_b64: examState.gradingFileB64,
          confirm_clear: !!(confirmBox && confirmBox.checked),
        });
        examClearDraftsForSession();
        examSetStatus(data.message || `Đã tổng hợp ${data.count || 0} mục điểm từ phiếu chấm.`);
        const applyBtn = document.getElementById("exam-grading-apply");
        if (applyBtn) applyBtn.classList.add("hidden");
        await loadExamEssay();
        await loadExamPractical();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không tổng hợp được phiếu chấm: ${err.message}`, true);
      }
    }

    async function examSaveAllEssayScores() {
      if (examIsDemo()) { let count=0; examState.essayItems.forEach((item,idx)=>{const input=document.getElementById(`exam-essay-points-${idx}`); const raw=input?input.value:""; if(String(raw).trim()==="")return; const pts=parseFloat(raw); if(!Number.isNaN(pts)&&pts>=0&&pts*1000<=item.max_milli){item.points_milli=Math.round(pts*1000); count++;}}); renderExamEssay(); examDemoStatus(`Đã mô phỏng lưu tất cả ${count} điểm tự luận mẫu trong một lượt`); return; }
      const items = [];
      for (let idx = 0; idx < examState.essayItems.length; idx++) {
        const item = examState.essayItems[idx];
        const input = document.getElementById(`exam-essay-points-${idx}`);
        const raw = input ? input.value : examDraft(examDraftKey('essay-points', item.machine_id, item.qid), "");
        if (String(raw).trim() === "") continue;
        const points = parseFloat(raw);
        if (Number.isNaN(points) || points < 0 || points * 1000 > item.max_milli) {
          examSetStatus(`Điểm tự luận của ${item.name} phải từ 0 đến ${(item.max_milli || 0) / 1000}. Chưa lưu dòng nào.`, true);
          return;
        }
        items.push({
          machine_id: item.machine_id,
          qid: item.qid,
          points_milli: Math.round(points * 1000),
          comment: ((document.getElementById(`exam-essay-comment-${idx}`) || {}).value ?? examDraft(examDraftKey('essay-comment', item.machine_id, item.qid), "")) || "",
        });
      }
      if (!items.length) {
        examSetStatus("Chưa có điểm tự luận nào được nhập trên màn hình.", true);
        return;
      }
      try {
        const data = await examApi("/api/exam/essay-scores-bulk", { items });
        for (const it of items) { delete examState.drafts[examDraftKey('essay-points', it.machine_id, it.qid)]; delete examState.drafts[examDraftKey('essay-comment', it.machine_id, it.qid)]; }
        examSetStatus(`Đã lưu tất cả ${data.count || items.length} điểm tự luận trong một lượt.`);
        await loadExamEssay();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không lưu được điểm tự luận: ${err.message}`, true);
      }
    }

    // ---------- Ngân hàng đề đợt 4 ----------
    function examBankSelected() {
      const sel = document.getElementById("exam-select");
      return examState.exams.find(e => e.id === (sel && sel.value)) || null;
    }
    function examBankSelectedChanged() {
      const exam = examBankSelected();
      if (!exam) return;
      const set = (id, value) => { const el = document.getElementById(id); if (el) el.value = value || ""; };
      set("exam-bank-title", `${exam.title || ""} (bản sao)`);
      set("exam-bank-subject", exam.subject);
      set("exam-bank-grade", exam.grade);
      set("exam-bank-level", exam.level);
      set("exam-bank-tags", (exam.tags || []).join(", "));
    }
    function examBankFillFilter(id, values, allLabel) {
      const sel = document.getElementById(id);
      if (!sel) return;
      const current = sel.value;
      sel.innerHTML = `<option value="">${escapeHtml(allLabel)}</option>` +
        (values || []).map(v => `<option value="${escapeHtml(v)}">${escapeHtml(v)}</option>`).join("");
      if ((values || []).includes(current)) sel.value = current;
    }
    async function examBankRefreshFilters() {
      if (examIsDemo()) { activateDemoExam(); renderDemoExamLists(); return; }
      try {
        const data = await examApi("/api/exam/bank-search", { query: "", subject: "", grade: "", level: "", tag: "", kind: "" });
        examBankFillFilter("exam-bank-filter-subject", data.subjects, "Tất cả môn");
        examBankFillFilter("exam-bank-filter-grade", data.grades, "Tất cả khối");
        examBankFillFilter("exam-bank-filter-level", data.levels, "Tất cả mức độ");
        examBankFillFilter("exam-bank-filter-tag", data.tags, "Tất cả nhãn");
      } catch (err) { /* danh mục lọc nạp lại khi bấm Tìm/Lọc */ }
    }
    async function examBankSearch() {
      if (examIsDemo()) { activateDemoExam(); const q=((document.getElementById("exam-bank-query")||{}).value||"").toLowerCase(); const matches=examState.exams.filter(e=>!q||`${e.title} ${e.subject} ${e.grade} ${e.tags.join(" ")}`.toLowerCase().includes(q)); const box=document.getElementById("exam-bank-matches"); if(box)box.innerHTML=`<div class="panel-note" style="margin-top:0">[Demo] Khớp ${matches.length}/${examState.exams.length} bộ đề mẫu.</div>`; examDemoStatus(`Ngân hàng mẫu: ${matches.length} bộ đề khớp`); return; }
      const get = id => (document.getElementById(id) || {}).value || "";
      try {
        const data = await examApi("/api/exam/bank-search", {
          query: get("exam-bank-query").trim(),
          subject: get("exam-bank-filter-subject"),
          grade: get("exam-bank-filter-grade"),
          level: get("exam-bank-filter-level"),
          tag: get("exam-bank-filter-tag"),
          kind: get("exam-bank-filter-kind"),
        });
        examBankFillFilter("exam-bank-filter-subject", data.subjects, "Tất cả môn");
        examBankFillFilter("exam-bank-filter-grade", data.grades, "Tất cả khối");
        examBankFillFilter("exam-bank-filter-level", data.levels, "Tất cả mức độ");
        examBankFillFilter("exam-bank-filter-tag", data.tags, "Tất cả nhãn");
        const matches = Array.isArray(data.matches) ? data.matches : [];
        examState.bankFilterIds = matches.map(m => m.id);
        const box = document.getElementById("exam-bank-matches");
        if (box) {
          const detail = matches.filter(m => (m.matched_questions || []).length).map(m => {
            const exam = examState.exams.find(e => e.id === m.id);
            return `<div style="margin-top:.25rem"><strong>${escapeHtml(exam ? exam.title : m.id)}</strong>` +
              m.matched_questions.map(q =>
                `<div class="panel-note" style="margin-top:0">Câu ${q.index} (${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)}): ${escapeHtml(q.text)}</div>`).join("") + `</div>`;
          }).join("");
          box.innerHTML = `<div class="panel-note" style="margin-top:0">Khớp ${matches.length}/${examState.exams.length} bộ đề. Danh sách bộ đề chỉ còn đề khớp; bấm Bỏ lọc để hiện lại tất cả.</div>${detail}`;
        }
        await loadExamList();
        examSetStatus(`Ngân hàng đề: ${matches.length} bộ đề khớp điều kiện tìm/lọc.`);
      } catch (err) {
        examSetStatus(`Không tìm/lọc được ngân hàng đề: ${err.message}`, true);
      }
    }
    async function examBankClearFilter() {
      if (examIsDemo()) { activateDemoExam(); ["exam-bank-query","exam-bank-filter-subject","exam-bank-filter-grade","exam-bank-filter-level","exam-bank-filter-tag","exam-bank-filter-kind"].forEach(id=>{const el=document.getElementById(id);if(el)el.value="";}); renderDemoExamAll(); examDemoStatus("Đã bỏ lọc, hiện toàn bộ ngân hàng đề mẫu"); return; }
      examState.bankFilterIds = null;
      for (const id of ["exam-bank-query", "exam-bank-filter-subject", "exam-bank-filter-grade", "exam-bank-filter-level", "exam-bank-filter-tag", "exam-bank-filter-kind"]) {
        const el = document.getElementById(id);
        if (el) el.value = "";
      }
      const box = document.getElementById("exam-bank-matches");
      if (box) box.innerHTML = "";
      await loadExamList();
      examSetStatus("Đã bỏ lọc, hiện toàn bộ ngân hàng đề.");
    }
    function examBankMetaValues() {
      return {
        level: (document.getElementById("exam-bank-level") || {}).value || "",
        tags: ((document.getElementById("exam-bank-tags") || {}).value || "").split(",").map(t => t.trim()).filter(Boolean),
      };
    }
    async function examBankSaveMeta() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng lưu mức độ/nhãn đề mẫu"); return; }
      const exam = examBankSelected();
      if (!exam) { examSetStatus("Chưa chọn bộ đề để gắn mức độ/nhãn.", true); return; }
      try {
        await examApi("/api/exam/bank-meta", { id: exam.id, ...examBankMetaValues() });
        examSetStatus(`Đã lưu mức độ/nhãn cho bộ đề “${exam.title}”.`);
        await loadExamList(exam.id);
      } catch (err) {
        examSetStatus(`Không lưu được mức độ/nhãn: ${err.message}`, true);
      }
    }
    async function examBankClone() {
      if (examIsDemo()) { examDemoStatus("Đã mô phỏng nhân bản đề mẫu"); return; }
      const exam = examBankSelected();
      if (!exam) { examSetStatus("Chưa chọn bộ đề để nhân bản.", true); return; }
      const get = id => ((document.getElementById(id) || {}).value || "").trim();
      try {
        const data = await examApi("/api/exam/bank-clone", {
          id: exam.id,
          title: get("exam-bank-title"),
          subject: get("exam-bank-subject"),
          grade: get("exam-bank-grade"),
          ...examBankMetaValues(),
        });
        examState.bankFilterIds = null;
        examSetStatus(`Đã nhân bản “${exam.title}” thành bộ đề mới. Thầy kiểm tra tên/môn/khối/mức độ ở phần Bộ đề đã lưu rồi phát đề như bình thường.`);
        addLog("info", ` Đã nhân bản bộ đề “${exam.title}”`);
        await loadExamList(data.id || "");
      } catch (err) {
        examSetStatus(`Không nhân bản được bộ đề: ${err.message}`, true);
      }
    }
    async function examBankLoadToEditor(includeAnswers) {
      if (examIsDemo()) { activateDemoExam(); examDemoStatus(includeAnswers?"Đã đưa đề mẫu kèm đáp án vào ô soạn":"Đã đưa đề mẫu không kèm đáp án vào ô soạn"); document.getElementById("exam-text").scrollIntoView({behavior:"smooth",block:"center"}); return; }
      const exam = examBankSelected();
      if (!exam) { examSetStatus("Chưa chọn bộ đề để đưa vào ô soạn.", true); return; }
      try {
        const data = await examApi("/api/exam/bank-exam-text", { id: exam.id, include_answers: !!includeAnswers });
        document.getElementById("exam-title").value = data.title || "";
        document.getElementById("exam-subject").value = data.subject || "";
        document.getElementById("exam-grade").value = data.grade || "";
        const levelEl = document.getElementById("exam-level");
        if (levelEl) levelEl.value = data.level || "";
        const tagsEl = document.getElementById("exam-tags");
        if (tagsEl) tagsEl.value = (data.tags || []).join(", ");
        document.getElementById("exam-text").value = data.text || "";
        examState.editingExamId = exam.id;
        examState.images = Array.isArray(data.images) ? data.images : [];
        examSetStatus(includeAnswers
          ? "Đã đưa đề kèm đáp án vào ô soạn ở tab Ra đề & Ngân hàng. Thầy sửa xong bấm Xem trước rồi Cập nhật bộ đề đang sửa để giữ nguyên mã đề, không sinh bản trùng; bấm Lưu bộ đề mới nếu muốn tạo bản riêng."
          : `Đã đưa đề không kèm đáp án vào ô soạn ở tab Ra đề & Ngân hàng${data.missing_answers ? ` (còn ${data.missing_answers} câu thiếu đáp án — thầy đánh dấu * / điền [[đáp án]])` : ""}. Bổ sung xong bấm Xem trước rồi Cập nhật bộ đề đang sửa.`);
        document.getElementById("exam-text").scrollIntoView({ behavior: "smooth", block: "center" });
      } catch (err) {
        examSetStatus(`Không đưa được đề vào ô soạn: ${err.message}`, true);
      }
    }
    async function examBankDownload(path, body, filename, doneText) {
      const res = await fetch(`${API_BASE}${path}`, {
        method: "POST", cache: "no-store",
        headers: authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify(body),
      });
      if (!res.ok) {
        let detail = `HTTP ${res.status}`;
        try { detail = (await res.json()).error || detail; } catch (e) {}
        throw new Error(detail);
      }
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 4000);
      examSetStatus(doneText);
    }
    function examBankStamp() {
      const d = new Date();
      const pad = n => String(n).padStart(2, "0");
      return `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}`;
    }
    async function examBankExport(all) {
      if (examIsDemo()) { examDemoStatus(all?"Không xuất gói chia sẻ tất cả đề thật trong Demo":"Không xuất gói chia sẻ đề thật trong Demo"); return; }
      const includeAnswers = !!(document.getElementById("exam-bank-include-answers") || {}).checked;
      const password = (document.getElementById("exam-bank-password") || {}).value || "";
      const ids = all ? examState.exams.map(e => e.id) : [examBankSelected() && examBankSelected().id].filter(Boolean);
      if (!ids.length) { examSetStatus("Chưa có bộ đề để xuất gói chia sẻ.", true); return; }
      if (includeAnswers && password.length < 8) {
        examSetStatus("Gói kèm đáp án bắt buộc đặt mật khẩu từ 8 ký tự ở ô Mật khẩu gói. Thầy đặt mật khẩu rồi gửi mật khẩu cho đồng nghiệp qua kênh riêng, không gửi cùng file gói.", true);
        return;
      }
      if (!includeAnswers && !password) {
        const ok = await showConfirmModal({
          title: "Xuất gói không kèm đáp án",
          message: "Gói này không có đáp án (đã gỡ thật) và không đặt mật khẩu. Đồng nghiệp nhập vào sẽ là bản nháp, bổ sung đáp án xong mới phát thi được. Thầy xuất gói chứ?",
          confirmText: "Xuất gói không đáp án",
          cancelText: "Hủy",
        });
        if (!ok) return;
      }
      try {
        await examBankDownload("/api/exam/bank-export",
          { ids, include_answers: includeAnswers, password },
          `qlpm-de-chia-se-${examBankStamp()}.qlpmde`,
          `Đã xuất gói chia sẻ ${ids.length} bộ đề${includeAnswers ? " kèm đáp án (đã mã hóa bằng mật khẩu)" : " không kèm đáp án"}. Gửi file .qlpmde cho đồng nghiệp; mật khẩu gửi qua kênh riêng.`);
        addLog("info", ` Đã xuất gói chia sẻ ${ids.length} bộ đề`);
      } catch (err) {
        examSetStatus(`Không xuất được gói chia sẻ: ${err.message}`, true);
      }
    }
    async function examBankBackup() {
      if (examIsDemo()) { examDemoStatus("Không sao lưu ngân hàng/ca thi/bảng điểm thật trong Demo"); return; }
      const password = (document.getElementById("exam-bank-password") || {}).value || "";
      if (!password) {
        const ok = await showConfirmModal({
          title: "Sao lưu không đặt mật khẩu",
          message: "Gói sao lưu chứa đáp án, ca thi và điểm học sinh. Không đặt mật khẩu thì ai có file cũng khôi phục/đọc được. Thầy nên đặt mật khẩu từ 8 ký tự. Vẫn sao lưu không mật khẩu chứ?",
          confirmText: "Sao lưu không mật khẩu",
          cancelText: "Quay lại đặt mật khẩu",
          danger: true,
        });
        if (!ok) return;
      } else if (password.length < 8) {
        examSetStatus("Mật khẩu gói sao lưu phải từ 8 ký tự trở lên.", true);
        return;
      }
      try {
        await examBankDownload("/api/exam/bank-backup", { password },
          `qlpm-sao-luu-ngan-hang-de-${examBankStamp()}.qlpmbk`,
          "Đã sao lưu toàn bộ ngân hàng đề + lịch sử + ca thi + bảng điểm + file thực hành đã thu. Thầy cất file .qlpmbk ở nơi an toàn (USB/ổ riêng), ghi nhớ mật khẩu.");
        addLog("info", " Đã sao lưu toàn bộ ngân hàng đề");
      } catch (err) {
        examSetStatus(`Không sao lưu được: ${err.message}`, true);
      }
    }
    async function examBankImportFile(input) {
      if (examIsDemo()) { input.value=""; examState.bankPackageB64=""; examDemoStatus("Không đọc gói đề/sao lưu thật trong Demo; xem trước gói mẫu giữ nguyên"); return; }
      const file = input.files && input.files[0];
      examState.bankPackageB64 = "";
      examState.bankPackageName = "";
      examState.bankPreview = null;
      const box = document.getElementById("exam-bank-import-preview");
      if (box) box.innerHTML = "";
      if (!file) return;
      if (file.size === 0) {
        examSetStatus("File gói đang trống (0 byte). Thầy chọn đúng file .qlpmde/.qlpmbk đã xuất.", true);
        return;
      }
      // Gói sao lưu lớn nhất chương trình tạo ra khoảng 48 MB; giới hạn
      // nhập phải cao hơn để bản sao lưu tự tạo luôn nhập lại được.
      if (file.size > 50 * 1024 * 1024) {
        examSetStatus("File gói quá lớn (trên 50 MB), không phải gói đề QLPM-AI hợp lệ.", true);
        return;
      }
      try {
        const buffer = await file.arrayBuffer();
        examState.bankPackageB64 = examBytesToBase64(new Uint8Array(buffer));
        examState.bankPackageName = file.name;
        examSetStatus(`Đã chọn gói “${file.name}” (${Math.round(file.size / 1024)} KB). Thầy nhập mật khẩu gói (nếu có) rồi bấm Kiểm tra gói trước khi nhập.`);
      } catch (err) {
        examSetStatus(`Không đọc được file gói: ${err.message}`, true);
      }
    }
    async function examBankImportPreview() {
      if (examIsDemo()) { activateDemoExam(); renderDemoExamAll(); examDemoStatus("Gói mẫu đã kiểm tra đạt"); return; }
      if (!examState.bankPackageB64) { examSetStatus("Thầy chọn file gói .qlpmde/.qlpmbk trước.", true); return; }
      const password = (document.getElementById("exam-bank-import-password") || {}).value || "";
      try {
        const data = await examApi("/api/exam/bank-import-preview", {
          package_b64: examState.bankPackageB64, password,
        });
        examState.bankPreview = data;
        const box = document.getElementById("exam-bank-import-preview");
        const when = data.created_unix ? new Date(data.created_unix * 1000).toLocaleString("vi-VN") : "";
        if (box) {
          box.innerHTML =
            `<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d">` +
            `<strong>Gói hợp lệ:</strong> ${data.kind === "backup" ? "sao lưu toàn bộ (.qlpmbk)" : "chia sẻ bộ đề (.qlpmde)"}` +
            `${data.encrypted ? " · có mật khẩu, đã mở đúng" : " · không mật khẩu, mã kiểm tra khớp"}` +
            `${when ? ` · tạo lúc ${escapeHtml(when)}` : ""}` +
            `${data.has_session ? ` · ${escapeHtml(data.session_summary || "có ca thi")}` : ""}` +
            `${data.usage_sessions ? ` · lịch sử ${data.usage_sessions} ca` : ""}` +
            `${data.practical_files ? ` · ${data.practical_files} file thực hành đã thu` : ""}</div>` +
            (data.session_room_warning
              ? `<div style="border:1px solid #f59e0b;background:#fffbeb;border-radius:.7rem;padding:.5rem .65rem;margin-top:.3rem;color:#92400e"><strong>Lưu ý phòng của ca thi:</strong> ${escapeHtml(data.session_room_warning)}</div>` +
                (data.requires_session_room_choice
                  ? `<div style="border:1px solid #f59e0b;border-radius:.7rem;padding:.5rem .65rem;margin-top:.3rem">` +
                    `<div style="font-weight:700;margin-bottom:.3rem">Thầy chọn cách xử lý ca thi thuộc phòng “${escapeHtml(data.session_room_name || "")}”:</div>` +
                    `<label style="display:flex;gap:.45rem;align-items:flex-start;cursor:pointer"><input type="radio" name="exam-bank-session-room-choice" value="current" /> <span><strong>Gắn ca vào phòng hiện tại “${escapeHtml(data.current_room_name || "")}”</strong> — điều khiển ca ngay tại phòng đang giám sát.</span></label>` +
                    `<label style="display:flex;gap:.45rem;align-items:flex-start;cursor:pointer;margin-top:.3rem"><input type="radio" name="exam-bank-session-room-choice" value="keep" /> <span><strong>Giữ nguyên phòng “${escapeHtml(data.session_room_name || "")}”</strong> — chỉ điều khiển được ca khi chuyển sang đúng phòng đó.</span></label></div>`
                  : "")
              : "") +
            (data.exams || []).map(e =>
              `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.4rem .6rem;margin-top:.3rem">` +
              `<strong>${escapeHtml(e.title)}</strong> — ${escapeHtml(e.subject || "")} ${escapeHtml(e.grade || "")}` +
              `${e.level ? ` · ${escapeHtml(e.level)}` : ""}${(e.tags || []).length ? ` · #${e.tags.map(t => escapeHtml(t)).join(" #")}` : ""}` +
              ` · ${e.question_count} câu · ${e.has_answers ? "kèm đáp án" : `<span style="color:#b45309;font-weight:700">không kèm đáp án (nháp, thiếu ${e.missing_answers} câu)</span>`}` +
              `${e.duplicate ? ` · <span style="color:#b45309;font-weight:700">trùng đề đã có trong ngân hàng</span>` : ""}</div>`).join("");
        }
        examSetStatus("Gói đã kiểm tra đạt. Thầy chọn cách nhập rồi bấm Nhập / Khôi phục gói.");
      } catch (err) {
        examState.bankPreview = null;
        examSetStatus(`Gói chưa nhập được: ${err.message}`, true);
      }
    }
    async function examBankImport() {
      if (examIsDemo()) { const mode=(document.getElementById("exam-bank-import-mode")||{}).value||"merge"; if(mode==="replace"){const ok=await showConfirmModal({title:"Khôi phục thay thế toàn bộ",message:"Thay toàn bộ ngân hàng mẫu bằng gói sao lưu mẫu?",confirmText:"Khôi phục thay thế",danger:true}); if(!ok)return;} examDemoStatus("Đã mô phỏng nhập/khôi phục gói mẫu"); return; }
      if (!examState.bankPackageB64) { examSetStatus("Thầy chọn file gói .qlpmde/.qlpmbk trước.", true); return; }
      const mode = (document.getElementById("exam-bank-import-mode") || {}).value || "merge";
      if (mode === "replace") {
        const ok = await showConfirmModal({
          title: "Khôi phục thay thế toàn bộ",
          message: "Toàn bộ ngân hàng đề, lịch sử, ca thi và file thực hành hiện tại sẽ được thay bằng dữ liệu trong gói sao lưu. Chương trình tự giữ một bản sao lưu trạng thái hiện tại trong server_data trước khi thay. Đang có ca chưa kết thúc thì khôi phục sẽ bị từ chối. Thầy khôi phục chứ?",
          confirmText: "Khôi phục thay thế",
          cancelText: "Hủy",
          danger: true,
        });
        if (!ok) return;
      }
      const password = (document.getElementById("exam-bank-import-password") || {}).value || "";
      const roomChoiceEl = document.querySelector('input[name="exam-bank-session-room-choice"]:checked');
      const sessionRoomChoice = roomChoiceEl ? roomChoiceEl.value : "";
      if (examState.bankPreview && examState.bankPreview.requires_session_room_choice && !sessionRoomChoice) {
        examSetStatus("Ca thi trong gói thuộc phòng khác. Thầy chọn “Gắn ca vào phòng hiện tại” hoặc “Giữ nguyên phòng của ca” ở phần kiểm tra gói rồi mới nhập; chương trình không tự đổi phòng.", true);
        return;
      }
      try {
        const data = await examApi("/api/exam/bank-import", {
          package_b64: examState.bankPackageB64,
          password,
          mode,
          import_duplicates: !!(document.getElementById("exam-bank-import-duplicates") || {}).checked,
          session_room_choice: sessionRoomChoice,
        });
        examState.bankFilterIds = null;
        examSetStatus(data.message || "Đã nhập gói vào ngân hàng đề.");
        addLog("info", ` ${data.message || "Đã nhập gói ngân hàng đề"}`);
        await loadExamList();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không nhập/khôi phục được gói: ${err.message}`, true);
      }
    }
    async function examBankHistory(all) {
      if (examIsDemo()) { activateDemoExam(); renderDemoExamAll(); examDemoStatus(all?"Đã tải lịch sử toàn bộ ngân hàng mẫu":"Đã tải lịch sử bộ đề mẫu đang chọn"); return; }
      const exam = examBankSelected();
      if (!all && !exam) { examSetStatus("Chưa chọn bộ đề để xem lịch sử.", true); return; }
      try {
        const data = await examApi("/api/exam/bank-history", { exam_id: all ? "" : exam.id });
        const box = document.getElementById("exam-bank-history");
        if (!box) return;
        const exams = Array.isArray(data.exams) ? data.exams : [];
        if (!exams.length) {
          box.innerHTML = `<span class="panel-note">Chưa có lịch sử sử dụng nào.</span>`;
          return;
        }
        box.innerHTML = exams.map(e => {
          const last = e.last_used_unix ? new Date(e.last_used_unix * 1000).toLocaleString("vi-VN") : "chưa dùng";
          const sessions = (e.sessions || []).map(s =>
            `<div class="panel-note" style="margin-top:0">Ca lớp ${escapeHtml(s.class_name)} · ${s.started_unix ? escapeHtml(new Date(s.started_unix * 1000).toLocaleString("vi-VN")) : ""} · ${s.counted_count}/${s.roster_count} học sinh đã vào bài · trạng thái ${escapeHtml(s.state)}</div>`).join("");
          const rows = (e.questions || []).map((q, idx) => {
            const warnings = (q.warnings || []).map(w => {
              const color = w.level === "danger" ? "#b91c1c" : (w.level === "warn" ? "#b45309" : "#475569");
              return `<div style="color:${color};font-weight:${w.level === "info" ? "400" : "700"}">⚠ ${escapeHtml(w.message)}</div>`;
            }).join("");
            const dist = (q.distribution || []).map(d =>
              `<span style="${d.is_correct ? "font-weight:800;color:#14532d" : ""}">${escapeHtml(d.id)}: ${d.count}${d.is_correct ? " ✓" : ""}</span>`).join(" · ");
            return `<tr><td style="padding:.25rem .4rem"><strong>Câu ${idx + 1}</strong> · ${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)}<br><span class="panel-note" style="margin-top:0">${escapeHtml(String(q.text || "").slice(0, 140))}</span></td>` +
              `<td style="padding:.25rem .4rem;white-space:nowrap">${q.counted} bài<br>${q.sessions} ca</td>` +
              `<td style="padding:.25rem .4rem;white-space:nowrap">${q.counted ? `${q.avg_pct}%` : "—"}</td>` +
              `<td style="padding:.25rem .4rem;white-space:nowrap">Đúng ${q.full} · Một phần ${q.partial}<br>Sai ${q.wrong} · Trống ${q.blank}</td>` +
              `<td style="padding:.25rem .4rem">${dist || "—"}${warnings}</td></tr>`;
          }).join("");
          return `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.5rem .65rem;margin-top:.4rem">` +
            `<strong>${escapeHtml(e.title)}</strong>${e.exists ? "" : " (đề đã xóa, còn lịch sử)"} · đã dùng ${e.uses} ca · lần gần nhất: ${escapeHtml(last)} · tổng ${e.total_counted} lượt học sinh vào bài` +
            `${e.warning_count ? ` · <span style="color:#b91c1c;font-weight:800">${e.warning_count} cảnh báo cần xem</span>` : ""}` +
            `${sessions}` +
            `<table style="width:100%;border-collapse:collapse;font-size:.78rem;margin-top:.35rem"><thead><tr>` +
            ["Câu", "Số bài", "Điểm TB", "Kết quả", "Phân bố lựa chọn / cảnh báo"].map(h =>
              `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem;white-space:nowrap">${h}</th>`).join("") +
            `</tr></thead><tbody>${rows}</tbody></table></div>`;
        }).join("");
        examSetStatus(all ? "Đã tải lịch sử toàn bộ ngân hàng đề." : `Đã tải lịch sử bộ đề “${exam.title}”.`);
      } catch (err) {
        examSetStatus(`Không tải được lịch sử ngân hàng đề: ${err.message}`, true);
      }
    }
