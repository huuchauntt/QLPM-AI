    // === KIỂM TRA TRÊN PHÒNG MÁY (exam đợt 1) ===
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
    //   GET  /api/exam/essay-queue     -> {ok, items:[{machine_id,student_id,name,qid,question_text,max_milli,
    //                                        answer_text,points_milli,comment,submitted}]}
    //   POST /api/exam/essay-score {machine_id,qid,points_milli,comment} -> {ok}
    //   GET  /api/exam/export.xlsx | /api/exam/export.csv -> file tải về
    // Lỗi: HTTP lỗi hoặc {ok:false,error:"..."} (riêng preview trả 200 kèm
    // ok:false + errors[] để hiện đủ lỗi đề cho giáo viên sửa một lượt).
    if (typeof POPUP_PANEL_IDS !== "undefined" && !POPUP_PANEL_IDS.includes("exam-panel")) {
      POPUP_PANEL_IDS.push("exam-panel");
    }
    let examState = { exams: [], roster: [], session: null, essayItems: [] };
    let examPollTimer = null;
    const EXAM_KIND_LABELS = { mcq: "Trắc nghiệm", true_false: "Đúng/Sai", fill: "Điền khuyết", essay: "Tự luận" };

    function examSetStatus(text, isError = false) {
      const el = document.getElementById("exam-status");
      if (!el) return;
      el.textContent = text || "";
      el.style.color = isError ? "#b91c1c" : "";
      el.style.fontWeight = isError ? "700" : "";
    }

    function examRequireLive() {
      if (!liveMode || forceDemoPreview) {
        examSetStatus("Chưa kết nối máy giáo viên thật nên chưa dùng được kiểm tra. Thầy mở QLPM_AI_Server rồi bấm lại (nhập file đề/danh sách lớp vẫn đọc được tại đây).", true);
        return false;
      }
      return true;
    }

    // Cùng mẫu fetch + authHeaders như scheduleRequest; preview cần đọc cả
    // thân ok:false nên có allowOkFalse.
    async function examApi(path, body = null, allowOkFalse = false) {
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

    async function toggleExamPanel() {
      const panel = document.getElementById("exam-panel");
      if (!panel) return;
      if (examPanelIsOpen()) {
        panel.classList.add("hidden");
        if (examPollTimer) { clearInterval(examPollTimer); examPollTimer = null; }
        return;
      }
      closeAllPopups("exam-panel");
      panel.classList.remove("hidden");
      renderExamRoster();
      if (!examRequireLive()) return;
      await loadExamList();
      await loadExamStatus();
      if (examState.session) await loadExamEssay();
      if (examPollTimer) clearInterval(examPollTimer);
      examPollTimer = setInterval(() => {
        if (!examPanelIsOpen()) { clearInterval(examPollTimer); examPollTimer = null; return; }
        loadExamStatus(true);
      }, 2500);
    }

    // ---------- Bộ đề ----------
    async function loadExamList(selectId = "") {
      if (!examRequireLive()) return;
      try {
        const data = await examApi("/api/exam/list");
        examState.exams = Array.isArray(data.exams) ? data.exams : [];
        const sel = document.getElementById("exam-select");
        if (sel) {
          const current = selectId || sel.value;
          sel.innerHTML = examState.exams.length
            ? examState.exams.map(e =>
                `<option value="${escapeHtml(e.id)}">${escapeHtml(e.title || "(chưa đặt tên)")} — ${escapeHtml(e.subject || "")} ${escapeHtml(e.grade || "")} · ${e.question_count} câu${e.essay_count ? ` (${e.essay_count} tự luận)` : ""} · ${((e.total_milli || 0) / 1000)} điểm</option>`).join("")
            : `<option value="">Chưa có bộ đề nào — nhập đề ở mục 1 rồi bấm Lưu bộ đề</option>`;
          if (current && examState.exams.some(e => e.id === current)) sel.value = current;
        }
      } catch (err) {
        examSetStatus(`Không tải được danh sách bộ đề: ${err.message}`, true);
      }
    }

    function examFormValues() {
      return {
        title: document.getElementById("exam-title").value.trim(),
        subject: document.getElementById("exam-subject").value.trim(),
        grade: document.getElementById("exam-grade").value.trim(),
        text: document.getElementById("exam-text").value,
      };
    }

    async function examPreview() {
      if (!examRequireLive()) return;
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
        html += questions.map((q, idx) => {
          const correct = Array.isArray(q.correct) ? q.correct : [];
          let detail = "";
          if (Array.isArray(q.options) && q.options.length) {
            detail = q.options.map((opt, oi) => {
              const isCorrect = q.kind === "true_false"
                ? String(correct[oi] ?? "") === "1"
                : correct.includes(opt.id);
              return `<div style="${isCorrect ? "font-weight:800;color:#14532d" : ""}">${escapeHtml(opt.id)}. ${escapeHtml(opt.text)}${isCorrect ? " ✓ đáp án" : ""}</div>`;
            }).join("");
          } else if (q.kind === "fill") {
            detail = `<div>Đáp án chấp nhận: ${correct.map(c => `<strong>${escapeHtml(c)}</strong>`).join(" · ")}</div>`;
          } else if (q.kind === "essay" && correct.length) {
            detail = `<div class="panel-note" style="margin-top:0">Gợi ý chấm: ${escapeHtml(correct[0])}</div>`;
          }
          return `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.45rem .6rem;margin-top:.35rem">` +
            `<strong>Câu ${idx + 1}</strong> · ${escapeHtml(EXAM_KIND_LABELS[q.kind] || q.kind)} · ${q.points} điểm<br>${escapeHtml(q.text)}${detail}</div>`;
        }).join("");
        if (box) box.innerHTML = html;
        examSetStatus(errors.length ? "Đề còn lỗi, chưa lưu được." : `Xem trước đạt: ${questions.length} câu.`, !!errors.length);
      } catch (err) {
        examSetStatus(`Không xem trước được đề: ${err.message}`, true);
      }
    }

    async function examSave() {
      if (!examRequireLive()) return;
      const values = examFormValues();
      if (!values.title) { examSetStatus("Thầy nhập tên bài kiểm tra trước khi lưu bộ đề.", true); return; }
      if (!values.text.trim()) { examSetStatus("Nội dung đề đang trống.", true); return; }
      try {
        const data = await examApi("/api/exam/save", values);
        examSetStatus("Đã lưu bộ đề. Thầy chọn đề ở mục 2 rồi nhập danh sách lớp ở mục 3.");
        addLog("info", ` Đã lưu bộ đề kiểm tra “${values.title}”`);
        await loadExamList(data.id || "");
      } catch (err) {
        examSetStatus(`Không lưu được bộ đề: ${err.message}`, true);
      }
    }

    async function examDeleteSelected() {
      if (!examRequireLive()) return;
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
      let offset = view.getUint32(eocd + 16, true);
      const decoder = new TextDecoder("utf-8");
      const entries = new Map();
      for (let n = 0; n < count; n++) {
        if (view.getUint32(offset, true) !== 0x02014b50) break;
        const method = view.getUint16(offset + 10, true);
        const compSize = view.getUint32(offset + 20, true);
        const nameLen = view.getUint16(offset + 28, true);
        const extraLen = view.getUint16(offset + 30, true);
        const commentLen = view.getUint16(offset + 32, true);
        const localOffset = view.getUint32(offset + 42, true);
        const name = decoder.decode(bytes.subarray(offset + 46, offset + 46 + nameLen));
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

    function examParagraphText(p) {
      let text = "";
      const walker = p.getElementsByTagName("*");
      for (const node of walker) {
        if (node.localName === "t") text += node.textContent;
        else if (node.localName === "tab") text += "\t";
        else if (node.localName === "br" || node.localName === "cr") text += "\n";
      }
      return text.trim();
    }

    async function examDocxToText(file) {
      const entries = await examUnzip(await file.arrayBuffer());
      const xml = examXmlText(entries, "word/document.xml");
      if (!xml) throw new Error("File .docx thiếu word/document.xml, có thể file hỏng hoặc không phải Word.");
      const doc = new DOMParser().parseFromString(xml, "application/xml");
      const body = doc.getElementsByTagName("*");
      let bodyEl = null;
      for (const node of body) if (node.localName === "body") { bodyEl = node; break; }
      if (!bodyEl) throw new Error("Không đọc được nội dung chính của file Word.");
      const lines = [];
      for (const child of bodyEl.children) {
        if (child.localName === "p") {
          const text = examParagraphText(child);
          if (text) lines.push(text);
        } else if (child.localName === "tbl") {
          for (const tr of child.children) {
            if (tr.localName !== "tr") continue;
            const cells = [];
            for (const tc of tr.children) {
              if (tc.localName !== "tc") continue;
              const parts = [];
              for (const p of tc.getElementsByTagName("*")) {
                if (p.localName === "p") {
                  const text = examParagraphText(p);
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
      return lines.join("\n");
    }

    async function examImportFile(input) {
      const file = input.files && input.files[0];
      input.value = "";
      if (!file) return;
      try {
        const lower = file.name.toLowerCase();
        let text;
        if (lower.endsWith(".docx")) text = await examDocxToText(file);
        else if (lower.endsWith(".txt")) text = await file.text();
        else throw new Error("Chỉ nhập được file đề .docx hoặc .txt.");
        document.getElementById("exam-text").value = text;
        const titleEl = document.getElementById("exam-title");
        if (!titleEl.value.trim()) titleEl.value = file.name.replace(/\.(docx|txt)$/i, "");
        examSetStatus(`Đã đọc file “${file.name}” vào ô nội dung đề. Thầy kiểm tra/sửa rồi bấm Xem trước.`);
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
      let sheetXml = examXmlText(entries, "xl/worksheets/sheet1.xml");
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
      let idCol = 0, nameCol = 1, machineCol = 2, start = 0;
      const header = clean[0].map(v => v.toLowerCase());
      const looksHeader = header.some(v => /mã|họ|tên|học sinh|máy|sbd|^id$|^name$/.test(v));
      if (looksHeader) {
        start = 1;
        idCol = header.findIndex(v => /mã|sbd|^id$/.test(v));
        nameCol = header.findIndex(v => /họ|tên|học sinh|^name$/.test(v));
        machineCol = header.findIndex(v => /máy/.test(v));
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
        if (!name) continue;
        roster.push({
          student_id: (idCol >= 0 && r[idCol]) ? r[idCol] : `HS${String(roster.length + 1).padStart(2, "0")}`,
          name,
          machine_id: machineCol >= 0 ? (r[machineCol] || "") : "",
        });
      }
      return roster;
    }

    function examSetRoster(roster, sourceLabel) {
      examState.roster = roster;
      renderExamRoster();
      examSetStatus(roster.length
        ? `Đã đọc ${roster.length} học sinh từ ${sourceLabel}. Bấm “Gán máy theo thứ tự máy online” hoặc chọn máy từng dòng.`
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
      examState.roster.forEach((student, idx) => {
        student.machine_id = online[idx] ? online[idx].machineId : "";
      });
      renderExamRoster();
      const missing = examState.roster.length - online.length;
      examSetStatus(missing > 0
        ? `Chỉ có ${online.length} máy đang trực tuyến cho ${examState.roster.length} học sinh: ${missing} em cuối chưa có máy. Thầy bật thêm máy hoặc bỏ bớt dòng (học sinh vắng).`
        : `Đã gán ${examState.roster.length} học sinh vào máy theo thứ tự số máy.`,
        missing > 0);
    }

    function examRosterMachineChanged(idx, select) {
      if (examState.roster[idx]) examState.roster[idx].machine_id = select.value;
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
        ["STT", "Mã HS", "Họ tên", "Máy", ""].map(h =>
          `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        examState.roster.map((student, idx) =>
          `<tr><td style="padding:.2rem .4rem">${idx + 1}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(student.student_id)}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(student.name)}</td>` +
          `<td style="padding:.2rem .4rem"><select onchange="examRosterMachineChanged(${idx}, this)" title="Máy của học sinh này" style="border:1px solid #cde3e9;border-radius:.45rem;background:#f8fbfc;padding:.25rem .4rem">${optionsFor(student.machine_id)}</select></td>` +
          `<td style="padding:.2rem .4rem"><button class="panel-btn" onclick="examRosterRemove(${idx})" title="Bỏ học sinh này khỏi ca (ví dụ học sinh vắng)">Bỏ</button></td></tr>`).join("") +
        `</tbody></table>`;
    }

    // ---------- Sẵn sàng + phát đề ----------
    function examReadinessProblems() {
      const problems = [];
      const sel = document.getElementById("exam-select");
      if (!sel || !sel.value) problems.push("Chưa chọn bộ đề đã lưu (mục 2).");
      if (!document.getElementById("exam-class").value.trim()) problems.push("Chưa nhập tên lớp.");
      const duration = parseInt(document.getElementById("exam-duration").value, 10);
      if (!(duration >= 1 && duration <= 600)) problems.push("Thời gian làm bài phải từ 1 đến 600 phút.");
      if (!examState.roster.length) problems.push("Chưa có danh sách lớp (mục 3).");
      const onlineById = new Map(examOnlineStations().map(s => [s.machineId, s]));
      const seenMachines = new Set(), seenStudents = new Set();
      for (const student of examState.roster) {
        if (seenStudents.has(student.student_id)) problems.push(`Mã học sinh ${student.student_id} bị trùng.`);
        seenStudents.add(student.student_id);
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
      if (examState.session && examState.session.state !== "finished") {
        problems.push("Đang có ca kiểm tra chưa kết thúc; thầy kết thúc ca hiện tại trước khi phát ca mới.");
      }
      return problems;
    }

    async function examCheckReadiness() {
      if (examRequireLive()) await loadExamStatus(true);
      renderExamRoster();
      const problems = examReadinessProblems();
      const box = document.getElementById("exam-readiness");
      if (box) {
        box.innerHTML = problems.length
          ? `<div style="border:1px solid #fcd34d;background:#fffbeb;border-radius:.7rem;padding:.5rem .65rem;color:#92400e"><strong>Chưa sẵn sàng:</strong><ul style="margin:.3rem 0 0 1.1rem">${problems.map(p => `<li>${escapeHtml(p)}</li>`).join("")}</ul></div>`
          : `<div style="border:1px solid #86efac;background:#f0fdf4;border-radius:.7rem;padding:.5rem .65rem;color:#14532d"><strong>Sẵn sàng phát đề:</strong> ${examState.roster.length} học sinh, mọi máy được gán đang trực tuyến.</div>`;
      }
      return problems.length === 0;
    }

    async function examStart() {
      if (!examRequireLive()) return;
      if (!(await examCheckReadiness())) {
        examSetStatus("Chưa phát đề được, thầy xử lý các mục chưa sẵn sàng ở trên.", true);
        return;
      }
      const sel = document.getElementById("exam-select");
      const exam = examState.exams.find(e => e.id === sel.value);
      const className = document.getElementById("exam-class").value.trim();
      const duration = parseInt(document.getElementById("exam-duration").value, 10);
      const overwrite = examState.session && examState.session.state === "finished";
      const ok = await showConfirmModal({
        title: "Phát đề kiểm tra",
        message: `Phát đề “${exam ? exam.title : ""}” cho lớp ${className}: ${examState.roster.length} học sinh, ${duration} phút, ` +
          `${document.getElementById("exam-lock-internet").checked ? "khóa Internet, " : "không khóa Internet, "}` +
          `${document.getElementById("exam-show-score").checked ? "hiện điểm sau khi nộp" : "không hiện điểm cho học sinh"}. ` +
          `Danh sách lớp và gán máy bị khóa từ lúc phát.` +
          (overwrite ? " Ca trước đã kết thúc sẽ bị thay bằng ca mới — thầy xuất Excel ca trước nếu chưa xuất." : ""),
        confirmText: "Phát đề",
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
          roster: examState.roster.map(s => ({
            student_id: s.student_id, name: s.name, machine_id: s.machine_id,
          })),
        });
        const notReady = Array.isArray(data.not_ready) ? data.not_ready : [];
        examSetStatus(`Đã phát đề cho lớp ${className}${data.sent !== undefined ? ` (${data.sent} máy nhận đề)` : ""}.` +
          (notReady.length ? ` Máy chưa nhận được: ${notReady.join(", ")} — máy kết nối lại sẽ tự nhận đề và bài làm cũ.` : ""),
          !!notReady.length);
        addLog("info", ` Đã phát đề kiểm tra lớp ${className} (${examState.roster.length} học sinh, ${duration} phút)`);
        await loadExamStatus();
      } catch (err) {
        examSetStatus(`Không phát được đề: ${err.message}`, true);
      }
    }

    // ---------- Trạng thái ca + thao tác ----------
    async function loadExamStatus(silent = false) {
      if (!liveMode || forceDemoPreview) return;
      try {
        const data = await examApi("/api/exam/status");
        examState.session = data.session || null;
        renderExamSession();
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
      const session = examState.session;
      if (!session) {
        if (summaryEl) summaryEl.textContent = "Chưa có ca kiểm tra nào.";
        if (box) box.innerHTML = "";
        return;
      }
      const stateLabel = { running: "Đang làm bài", expired: "Hết giờ", finished: "Đã kết thúc" }[session.state] || session.state;
      const sum = session.summary || {};
      if (summaryEl) {
        summaryEl.innerHTML =
          `<strong>${escapeHtml(session.title || "")}</strong> · Lớp ${escapeHtml(session.class_name || "")} · ${stateLabel}` +
          ` · Còn <strong>${examClock(session.remaining_secs)}</strong> / ${session.duration_mins} phút` +
          ` · Đã nộp ${sum.submitted ?? 0}/${sum.total ?? 0} · Máy sẵn sàng ${sum.ready ?? 0}/${sum.total ?? 0}` +
          (sum.pending_essay ? ` · Chờ chấm ${sum.pending_essay} câu tự luận` : "") +
          (session.lock_internet ? " · Khóa Internet" : "");
      }
      if (!box) return;
      const readinessLabel = {
        ready: "Sẵn sàng", offline: "Ngoại tuyến", unsupported: "Bản cũ chưa hỗ trợ", submitted: "Đã nộp",
      };
      box.innerHTML =
        `<table style="width:100%;border-collapse:collapse;font-size:.78rem"><thead><tr>` +
        ["Học sinh", "Máy", "Trạng thái máy", "Đã làm", "Nộp bài", "Tập trung", "Điểm tự động", "Tự luận", "Thang 10", "Thao tác"].map(h =>
          `<th style="text-align:left;border-bottom:1px solid #cde3e9;padding:.25rem .4rem;white-space:nowrap">${h}</th>`).join("") +
        `</tr></thead><tbody>` +
        (session.students || []).map(s =>
          `<tr style="${s.submitted ? "background:#f0fdf4" : ""}">` +
          `<td style="padding:.2rem .4rem">${escapeHtml(s.name)}<br><span class="panel-note">${escapeHtml(s.student_id)}</span></td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(s.machine_id)}</td>` +
          `<td style="padding:.2rem .4rem">${escapeHtml(readinessLabel[s.readiness] || s.readiness || "")}${s.version ? `<br><span class="panel-note">${escapeHtml(s.version)}</span>` : ""}</td>` +
          `<td style="padding:.2rem .4rem">${s.answered}/${s.total_questions}</td>` +
          `<td style="padding:.2rem .4rem">${s.submitted ? "Đã nộp" : (s.collect_requested ? "Đang thu…" : "Chưa nộp")}</td>` +
          `<td style="padding:.2rem .4rem">${s.seq ? (s.focus ? "Có" : "Mất tập trung") : "—"}</td>` +
          `<td style="padding:.2rem .4rem">${((s.auto_milli || 0) / 1000)}</td>` +
          `<td style="padding:.2rem .4rem">${((s.essay_milli || 0) / 1000)}${s.pending_essay ? `<br><span class="panel-note">chờ chấm ${s.pending_essay} câu</span>` : ""}</td>` +
          `<td style="padding:.2rem .4rem;font-weight:800">${Number(s.score10 || 0).toFixed(2)}</td>` +
          `<td style="padding:.2rem .4rem;white-space:nowrap">` +
          (s.submitted
            ? `<button class="panel-btn" onclick="examReopen(decodeURIComponent('${encodeURIComponent(s.machine_id)}'))" title="Mở lại bài đã nộp để học sinh sửa và nộp lại">Mở lại</button>`
            : `<button class="panel-btn" onclick="examCollectOne(decodeURIComponent('${encodeURIComponent(s.machine_id)}'))" title="Yêu cầu máy này niêm phong và gửi bài về ngay">Thu bài</button>`) +
          `</td></tr>`).join("") +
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
      const mins = parseInt(document.getElementById("exam-extend-mins").value, 10);
      if (!(mins >= 1 && mins <= 600)) { examSetStatus("Số phút gia hạn phải từ 1 đến 600.", true); return; }
      if (await examAction("/api/exam/extend", { mins }, `Đã gia hạn thêm ${mins} phút cho cả lớp.`)) {
        addLog("info", ` Đã gia hạn ca kiểm tra thêm ${mins} phút`);
      }
    }

    async function examCollectAll() {
      const ok = await showConfirmModal({
        title: "Thu bài cả lớp",
        message: "Yêu cầu mọi máy chưa nộp niêm phong và gửi bài về ngay? Học sinh không sửa bài được nữa sau khi máy niêm phong (thầy mở lại từng em nếu cần).",
        confirmText: "Thu cả lớp",
        cancelText: "Hủy",
      });
      if (ok) await examAction("/api/exam/collect", {}, "Đã gửi yêu cầu thu bài cả lớp.");
    }

    async function examFinish() {
      const ok = await showConfirmModal({
        title: "Kết thúc ca kiểm tra",
        message: "Kết thúc ca kiểm tra? Sau đó không phát đề/gia hạn được nữa; bài niêm phong gửi chậm vẫn được nhận. Thầy xuất Excel ở mục 4 và chấm tự luận ở mục 5.",
        confirmText: "Kết thúc ca",
        cancelText: "Hủy",
        danger: true,
      });
      if (ok && await examAction("/api/exam/finish", {}, "Đã kết thúc ca kiểm tra.")) {
        addLog("info", " Đã kết thúc ca kiểm tra");
        await loadExamEssay();
      }
    }

    function examCollectOne(machineId) {
      examAction("/api/exam/collect", { machine_id: machineId }, `Đã yêu cầu thu bài máy ${machineId}.`);
    }

    async function examReopen(machineId) {
      const ok = await showConfirmModal({
        title: "Mở lại bài đã nộp",
        message: `Mở lại bài của máy ${machineId} để học sinh sửa và nộp lại? Ca đã hết giờ/kết thúc sẽ chạy lại với tối thiểu 5 phút.`,
        confirmText: "Mở lại",
        cancelText: "Hủy",
      });
      if (ok) await examAction("/api/exam/reopen", { machine_id: machineId }, `Đã mở lại bài máy ${machineId}.`);
    }

    async function examExport(kind) {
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

    // ---------- Chấm tự luận ----------
    async function loadExamEssay() {
      if (!examRequireLive()) return;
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
      box.innerHTML = examState.essayItems.map((item, idx) => {
        const maxPoints = (item.max_milli || 0) / 1000;
        const current = item.points_milli === null || item.points_milli === undefined
          ? "" : item.points_milli / 1000;
        return `<div style="border:1px solid #d9ebf0;border-radius:.7rem;padding:.5rem .65rem;margin-top:.4rem">` +
          `<strong>${escapeHtml(item.name)}</strong> (${escapeHtml(item.student_id)} · máy ${escapeHtml(item.machine_id)})` +
          `${item.submitted ? "" : " · chưa nộp"} · tối đa ${maxPoints} điểm` +
          `${current === "" ? " · <strong>chưa chấm</strong>" : ` · đã chấm ${current} điểm`}<br>` +
          `<span class="panel-note" style="margin-top:0">${escapeHtml(item.question_text)}</span>` +
          `<div style="white-space:pre-wrap;background:#f8fbfc;border:1px solid #e2eef2;border-radius:.55rem;padding:.45rem .55rem;margin:.35rem 0">${escapeHtml(item.answer_text || "(bỏ trống)")}</div>` +
          `<div class="panel-actions" style="margin-top:0">` +
          `<label style="flex-direction:row;align-items:center;gap:.35rem">Điểm <input id="exam-essay-points-${idx}" type="number" min="0" max="${maxPoints}" step="0.25" value="${current}" style="width:80px" title="Điểm câu tự luận, tối đa ${maxPoints}" /></label>` +
          `<input id="exam-essay-comment-${idx}" type="text" maxlength="300" value="${escapeHtml(item.comment || "")}" placeholder="Nhận xét (không bắt buộc)" style="flex:1;min-width:180px;border:1px solid #cde3e9;border-radius:.55rem;background:#f8fbfc;padding:.38rem .5rem" />` +
          `<button class="panel-btn panel-btn-primary" onclick="examSaveEssayScore(${idx})" title="Lưu điểm câu tự luận này">Lưu điểm</button>` +
          `</div></div>`;
      }).join("");
    }

    async function examSaveEssayScore(idx) {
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
        examSetStatus(`Đã chấm ${points} điểm câu tự luận của ${item.name}.`);
        await loadExamEssay();
        await loadExamStatus(true);
      } catch (err) {
        examSetStatus(`Không lưu được điểm tự luận: ${err.message}`, true);
      }
    }
