    // === LIVE DESKTOP THUMBNAIL RENDERER ===
    function liveDesktopThumbnail(s, large = false) {
      const hCls = large ? "screen-frame screen-frame-large" : "thumb-h screen-frame";
      const safeApp = escapeHtml(s.app);
      if (s.appType === "python") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-[#1e293b] flex flex-col">
          <div class="bg-[#0f172a] px-2 py-1 flex items-center justify-between gap-1 text-xs text-slate-300">
            <span class="truncate font-mono">${icon("code", "ic-sm")} ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-[#157a94]"></span>
          </div>
          <div class="p-2 font-mono text-xs leading-snug text-slate-200 flex-1 overflow-hidden">
            <div class="truncate"><span class="text-[#a6d9e5]">for</span> i <span class="text-[#a6d9e5]">in</span> <span class="text-[#ffd467]">range</span>(1, 11):</div>
            <div class="pl-2 truncate"><span class="text-[#ffd467]">print</span>(<span class="text-[#fdb666]">"Tong ="</span>, t + i)</div>
            <div class="text-[#a6d9e5] mt-0.5 truncate">&gt;&gt;&gt; Tong = 55</div>
          </div>
        </div>`;
      }
      if (s.appType === "word") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-[#e9f2f6] flex flex-col">
          <div class="bg-[#157a94] px-2 py-1 flex items-center justify-between gap-1 text-xs text-white">
            <span class="truncate font-semibold">W  ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-white"></span>
          </div>
          <div class="p-1.5 flex-1 flex justify-center overflow-hidden">
            <div class="bg-white w-11/12 h-full rounded-sm shadow-sm p-1.5 text-[#1e293b] text-xs overflow-hidden">
              <div class="font-bold text-[#157a94] truncate">BÀI THỰC HÀNH TIN HỌC</div>
              <div class="text-[#475569] mt-0.5 line-clamp-2">${safeApp}</div>
            </div>
          </div>
        </div>`;
      }
      if (s.appType === "scratch") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-[#f8fbfc] flex flex-col">
          <div class="bg-[#157a94] px-2 py-1 flex items-center justify-between gap-1 text-xs text-white">
            <span class="truncate font-semibold">${icon("blocks", "ic-sm")} ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-white"></span>
          </div>
          <div class="grid grid-cols-12 gap-1 p-1.5 flex-1 overflow-hidden">
            <div class="col-span-7 space-y-1 overflow-hidden">
              <div class="px-1.5 py-0.5 rounded bg-[#ffd467] text-[#1e293b] font-semibold text-xs truncate">Khi bấm cờ</div>
              <div class="px-1.5 py-0.5 rounded bg-[#fdb666] text-[#1e293b] font-semibold text-xs truncate">Lặp 10 lần</div>
              <div class="px-1.5 py-0.5 rounded bg-[#157a94] text-white font-semibold text-xs truncate">Đi 15 bước</div>
            </div>
            <div class="col-span-5 rounded bg-white border border-[#cde3e9] flex flex-col items-center justify-center">
              <span>${icon("blocks")}</span>
              <span class="text-xs text-[#64748b]">x:42</span>
            </div>
          </div>
        </div>`;
      }
      if (s.appType === "excel") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-white flex flex-col">
          <div class="bg-[#16829b] px-2 py-1 flex items-center justify-between gap-1 text-xs text-white">
            <span class="truncate font-semibold">X  ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-white"></span>
          </div>
          <div class="px-2 py-0.5 bg-[#f3f7f9] border-b border-[#d9ebf0] font-mono text-xs text-[#0f4c5c] truncate">=IF(D2&gt;=8,"Giỏi","Khá")</div>
          <div class="grid grid-cols-3 text-xs flex-1">
            <div class="border-r border-b border-[#e2eef1] px-1.5 py-0.5 bg-[#a6d9e5]/30 font-semibold truncate">Tên</div>
            <div class="border-r border-b border-[#e2eef1] px-1.5 py-0.5 bg-[#a6d9e5]/30 font-semibold">Điểm</div>
            <div class="border-b border-[#e2eef1] px-1.5 py-0.5 bg-[#a6d9e5]/30 font-semibold">Loại</div>
            <div class="border-r border-[#e2eef1] px-1.5 py-0.5 truncate">An</div>
            <div class="border-r border-[#e2eef1] px-1.5 py-0.5">8.5</div>
            <div class="px-1.5 py-0.5 font-semibold text-[#157a94]">Giỏi</div>
          </div>
        </div>`;
      }
      if (s.appType === "ppt") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-[#f3f7f9] flex flex-col">
          <div class="bg-[#fdb666] px-2 py-1 flex items-center justify-between gap-1 text-xs text-[#1e293b]">
            <span class="truncate font-bold">P  ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-[#1e293b]"></span>
          </div>
          <div class="p-1.5 flex-1 flex items-center justify-center">
            <div class="w-11/12 h-full bg-white rounded border border-[#d9ebf0] p-1.5 flex flex-col justify-center">
              <div class="text-xs font-bold text-[#157a94] truncate">AN TOÀN INTERNET</div>
              <div class="text-xs text-[#64748b] truncate mt-0.5">Slide 3/6 · Nhóm 2</div>
            </div>
          </div>
        </div>`;
      }
      if (s.appType === "browser") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#cde3e9] bg-white flex flex-col">
          <div class="bg-[#136c82] px-2 py-1 flex items-center justify-between gap-1 text-xs text-white">
            <span class="truncate font-semibold">${icon("globe", "ic-sm")} ${safeApp}</span>
            <span class="shrink-0 w-2 h-2 rounded-full bg-white"></span>
          </div>
          <div class="p-2 flex-1 overflow-hidden text-xs">
            <div class="font-bold text-[#157a94] truncate">Trang học tập</div>
            <div class="text-[#475569] mt-0.5 truncate">${safeApp}</div>
          </div>
        </div>`;
      }
      if (s.appType === "clean_desktop") {
        return `<div class="${hCls} rounded-lg overflow-hidden border border-[#a6d9e5] bg-gradient-to-br from-[#e6f5f9] to-[#ffffff] flex flex-col justify-between p-2 text-xs">
          <div class="flex items-center justify-between">
            <span class="px-1.5 py-0.5 rounded bg-[#a6d9e5]/60 text-[#0f4c5c] font-semibold">Desktop sạch</span>
            <span class="text-[#157a94] font-bold"> MayTram</span>
          </div>
          <div class="text-center text-[#136c82] font-semibold">${icon("check", "ic-sm")} Đã đóng toàn bộ ứng dụng HS</div>
          <div class="text-[#64748b] truncate text-center">Sẵn sàng nhận lệnh mở ứng dụng mới</div>
        </div>`;
      }
      return `<div class="${hCls} rounded-lg bg-[#f4f9fb] border border-[#d9ebf0] p-2 text-xs">${safeApp}</div>`;
    }

    // Thumbnails need the token header, so they are fetched as blobs and
    // shown via object URLs (an <img src> cannot send headers).
    // Bounded queue (<=5 concurrent) keeps 40-50 PC grids responsive and
    // prioritizes the machine open in the HD modal.
    const thumbCache = new Map(); // machineId -> { seq, url, pendingSeq, pendingSince, errorSeq }
    const MAX_CONCURRENT_THUMBS = 5;
    const THUMB_MISSING_MS = 10000;
    const THUMB_STALE_MS = 20000;
    let lastGridStructureKey = "";
    let lastInspectorSig = "";

    const ThumbQueue = (() => {
      const priorityQueue = []; // [{ machineId, seq, epoch }]
      const normalQueue = [];
      const inFlight = new Map(); // machineId -> { seq, controller, epoch }
      let activeCount = 0;

      function dropQueued(queue, machineId) {
        for (let i = queue.length - 1; i >= 0; i--) {
          if (queue[i].machineId === machineId) queue.splice(i, 1);
        }
      }

      function enqueue(queue, item) {
        dropQueued(queue, item.machineId);
        queue.push(item);
      }

      function patchImages(machineId, seq, url) {
        document.querySelectorAll("img[data-thumb-machine]").forEach(img => {
          if (img.dataset.thumbMachine === machineId) {
            img.src = url;
            img.dataset.thumbSeq = String(seq);
            img.style.display = "";
          }
        });
        document.querySelectorAll("[data-thumb-waiting]").forEach(el => {
          if (el.dataset.thumbWaiting === machineId) el.remove();
        });
      }

      function pump() {
        while (activeCount < MAX_CONCURRENT_THUMBS) {
          const item = priorityQueue.shift() || normalQueue.shift();
          if (!item) break;
          const { machineId, seq, epoch } = item;
          if (epoch !== roomSwitchEpoch) continue;
          const cached = thumbCache.get(machineId);
          if (cached && cached.seq === seq && cached.url) continue;
          const controller = new AbortController();
          inFlight.set(machineId, { seq, controller, epoch });
          activeCount += 1;

          fetch(`${API_BASE}/api/thumb/${encodeURIComponent(machineId)}?seq=${seq}`, {
            cache: "no-store",
            headers: authHeaders(),
            signal: controller.signal,
          }).then(async res => {
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            const blob = await res.blob();
            if (epoch !== roomSwitchEpoch) return;
            const currentInFlight = inFlight.get(machineId);
            if (!currentInFlight || currentInFlight.seq !== seq) return;
            const current = thumbCache.get(machineId);
            if (current && current.seq > seq && current.url) return;
            const url = URL.createObjectURL(blob);
            if (current && current.url && current.url !== url) URL.revokeObjectURL(current.url);
            thumbCache.set(machineId, { seq, url, pendingSeq: seq, pendingSince: 0, errorSeq: -1 });
            patchImages(machineId, seq, url);
          }).catch(err => {
            if (err && err.name === "AbortError") return;
            if (epoch !== roomSwitchEpoch) return;
            const current = thumbCache.get(machineId);
            if (current && current.pendingSeq === seq) {
              current.pendingSeq = -1;
              current.errorSeq = seq;
              if (!current.url && liveMode && !forceDemoPreview) {
                const st = stations.find(x => x.machineId === machineId && x.status !== "offline");
                if (st) {
                  const cardEl = document.querySelector(`[data-card-uid="${CSS.escape(st.uid)}"]`);
                  if (cardEl && typeof patchStationCard === "function") patchStationCard(cardEl, st);
                  else renderGrid();
                }
              }
            }
          }).finally(() => {
            const cur = inFlight.get(machineId);
            if (cur && cur.controller === controller) inFlight.delete(machineId);
            activeCount = Math.max(0, activeCount - 1);
            pump();
          });
        }
      }

      return {
        ensure(s, priority = false) {
          if (!s || !s.machineId || !s.hasThumb || s.status === "offline") return "";
          const machineId = s.machineId;
          const seq = Number(s.thumbSeq || 0);
          const entry = thumbCache.get(machineId);
          if (entry && entry.seq === seq && entry.url) return entry.url;
          if (entry && entry.errorSeq === seq && !entry.url) return "";

          const flying = inFlight.get(machineId);
          if (flying) {
            if (flying.seq === seq && flying.epoch === roomSwitchEpoch) {
              return entry && entry.url ? entry.url : "";
            }
            if (seq > flying.seq || flying.epoch !== roomSwitchEpoch) {
              flying.controller.abort();
              inFlight.delete(machineId);
            }
          }

          const next = entry || { seq: -1, url: "", pendingSeq: -1, pendingSince: 0, errorSeq: -1 };
          if (next.pendingSeq !== seq) {
            next.pendingSeq = seq;
            next.pendingSince = Date.now();
            thumbCache.set(machineId, next);
          }
          const req = { machineId, seq, epoch: roomSwitchEpoch };
          if (priority) {
            dropQueued(normalQueue, machineId);
            enqueue(priorityQueue, req);
          } else {
            const alreadyPri = priorityQueue.some(x => x.machineId === machineId && x.seq === seq);
            if (!alreadyPri) enqueue(normalQueue, req);
          }
          pump();
          return next.url || "";
        },
        abortMachine(machineId) {
          dropQueued(priorityQueue, machineId);
          dropQueued(normalQueue, machineId);
          const flying = inFlight.get(machineId);
          if (flying) {
            flying.controller.abort();
            inFlight.delete(machineId);
          }
        },
        abortAll() {
          priorityQueue.length = 0;
          normalQueue.length = 0;
          inFlight.forEach(entry => {
            try { entry.controller.abort(); } catch (e) {}
          });
          inFlight.clear();
        },
      };
    })();

    function thumbObjectUrl(s, priority = false) {
      return ThumbQueue.ensure(s, priority);
    }

    // A blob that is not a decodable image counts as a picture error too.
    function markThumbImgError(img) {
      if (!img || !img.dataset) return;
      const machineId = img.dataset.thumbMachine || "";
      const seq = Number(img.dataset.thumbSeq || 0);
      if (!machineId) return;
      ThumbQueue.abortMachine(machineId);
      const entry = thumbCache.get(machineId) || { seq, url: "", pendingSeq: -1, pendingSince: 0, errorSeq: -1 };
      if (entry.errorSeq === seq && !entry.url) return;
      if (entry.url) URL.revokeObjectURL(entry.url);
      entry.errorSeq = seq;
      entry.url = "";
      entry.pendingSeq = -1;
      thumbCache.set(machineId, entry);
      if (liveMode && !forceDemoPreview) {
        const st = stations.find(x => x.machineId === machineId);
        if (st) {
          const cardEl = document.querySelector(`[data-card-uid="${CSS.escape(st.uid)}"]`);
          if (cardEl && typeof patchStationCard === "function") patchStationCard(cardEl, st);
          else renderGrid();
        }
      }
    }
    // "" = picture fine (or demo/offline/blanked), "waiting" = connected,
    // picture not here yet but still within the grace period, otherwise
    // the reason no picture is arriving: missing | error | stale.
    function thumbProblem(s) {
      if (!s || s.status === "offline" || s.blank) return "";
      if (!liveMode || forceDemoPreview) return "";
      const now = Date.now();
      if (!s.hasThumb) {
        return s.thumbMissingSince && now - s.thumbMissingSince >= THUMB_MISSING_MS
          ? "missing" : "waiting";
      }
      const entry = thumbCache.get(s.machineId);
      if (entry && entry.errorSeq === (s.thumbSeq || 0) && !entry.url) return "error";
      if (s.thumbSeqSince && now - s.thumbSeqSince >= THUMB_STALE_MS) return "stale";
      if (entry && !entry.url && entry.pendingSeq === (s.thumbSeq || 0)
          && entry.pendingSince && now - entry.pendingSince >= THUMB_MISSING_MS) return "error";
      return "";
    }
    function thumbProblemHint(problem) {
      if (problem === "missing") return "Máy đang kết nối nhưng chưa nhận được hình màn hình quá 10 giây. Kiểm tra máy học sinh còn bật, phần mềm MayTram còn chạy và mạng LAN ổn định; thử bấm Điều khiển HD để xem trực tiếp.";
      if (problem === "stale") return "Hình màn hình không cập nhật quá 20 giây (có thể đang đứng hình) dù máy vẫn kết nối. Kiểm tra máy học sinh và mạng LAN; thử bấm Điều khiển HD để xem trực tiếp.";
      return "Máy đang kết nối nhưng không tải được hình màn hình. Kiểm tra máy học sinh và mạng LAN; thử bấm Điều khiển HD để xem trực tiếp.";
    }

    function screenPreviewHTML(s, large = false) {
      const hCls = large ? "screen-frame screen-frame-large" : "thumb-h screen-frame";
      if (s.status === "offline") {
        // Crossed-out screen only, no wording: not connected.
        return `<div data-screen-mode="offline" class="${hCls} screen-offline rounded-lg flex flex-col items-center justify-center gap-1 text-xs p-2 text-center" title="Máy chưa kết nối (màn hình gạch chéo). Bật máy học sinh và kiểm tra đã cài đặt, chọn đúng tên phòng và mã phòng chưa." role="img" aria-label="Máy chưa kết nối">
          ${icon("monitor-off")}
        </div>`;
      }
      if (s.blank) {
        // Icon-only blank overlay; wording is in the tooltip / aria-label.
        return `<div data-screen-mode="blank" class="${hCls} rounded-lg bg-slate-800 text-[#ffffff] flex flex-col items-center justify-center text-xs p-2 text-center" title="Màn hình học sinh đang được che để chú ý nghe giảng" role="img" aria-label="Màn hình đang che">
          <span class="screen-state-icon text-[#ffd467]" aria-hidden="true">${icon("eye-off")}</span>
        </div>`;
      }
      const stateLabel = s.locked ? "Máy đang khóa (khóa phím và chuột)"
        : (s.alert ? (s.violationsCount ? `Cảnh báo vi phạm: ${s.violationsCount} lần` : "Máy có cảnh báo") : "");
      const stateBadge = !large ? ""
        : s.locked
        ? `<span class="screen-state-badge" title="${escapeHtml(stateLabel)}" aria-label="${escapeHtml(stateLabel)}" role="img">${icon("lock", "ic-sm")}</span>`
        : (s.alert
          ? `<span class="screen-state-badge" title="${escapeHtml(stateLabel)}" aria-label="${escapeHtml(stateLabel)}" role="img">${icon("alert", "ic-sm")}${s.violationsCount ? `<span aria-hidden="true">${escapeHtml(s.violationsCount)}</span>` : ""}</span>`
          : "");
      const problem = thumbProblem(s);
      if (problem && problem !== "waiting") {
        // Connected but no picture arriving: blue screen, flashing "!".
        return `<div data-screen-mode="problem" class="relative ${hCls} screen-no-thumb rounded-lg overflow-hidden flex flex-col items-center justify-center gap-1 text-xs p-2 text-center" title="${escapeHtml(thumbProblemHint(problem))}" role="img" aria-label="Máy đang kết nối nhưng không nhận được hình màn hình">
          <span data-slot="state-badge">${stateBadge}</span>
          <span class="screen-no-thumb-mark" aria-hidden="true">!</span>
          <span class="font-semibold">Không nhận được hình màn hình</span>
        </div>`;
      }
      if (problem === "waiting") {
        return `<div data-screen-mode="waiting" class="relative ${hCls} screen-waiting rounded-lg overflow-hidden flex flex-col items-center justify-center gap-1 text-xs p-2 text-center" title="Máy vừa kết nối, đang chờ hình màn hình đầu tiên gửi về" role="img" aria-label="Đang chờ hình màn hình">
          <span data-slot="state-badge">${stateBadge}</span>
          ${icon("clock")}
          <span class="font-semibold">Đang chờ hình màn hình…</span>
        </div>`;
      }
      if (liveMode && !forceDemoPreview && s.hasThumb && s.machineId) {
        const thumbUrl = thumbObjectUrl(s, false);
        const fmtLabel = String(s.thumbFormat || "jpeg").toLowerCase() === "bmp" ? "LIVE BMP" : "LIVE JPEG";
        const waitingOverlay = thumbUrl ? "" : `<div data-thumb-waiting="${escapeHtml(s.machineId)}" class="absolute inset-0 screen-waiting flex flex-col items-center justify-center gap-1 text-xs p-2 text-center" title="Đang tải hình màn hình học sinh">${icon("clock")}<span class="font-semibold">Đang tải hình màn hình…</span></div>`;
        return `<div data-screen-mode="live" data-screen-machine="${escapeHtml(s.machineId)}" class="relative ${hCls} rounded-lg overflow-hidden border ${s.locked || s.alert ? "border-[#fdb666]" : "border-[#cde3e9]"} bg-[#0f172a] flex items-center justify-center" title="Màn hình trực tiếp của máy học sinh (${fmtLabel})">
          <img data-thumb-machine="${escapeHtml(s.machineId)}" data-thumb-seq="${escapeHtml(s.thumbSeq || 0)}" onerror="markThumbImgError(this)" src="${escapeHtml(thumbUrl || "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")}" alt="Màn hình ${escapeHtml(stationNumberLabel(s))}" class="w-full h-full object-contain" />
          ${waitingOverlay}
          <span data-slot="state-badge">${stateBadge}</span>
        </div>`;
      }
      if (s.locked) {
        return `<div data-screen-mode="locked-demo" class="${hCls} rounded-lg bg-[#fdb666]/25 border border-[#fdb666] flex flex-col items-center justify-center text-xs p-2 text-center" title="Máy đang khóa (khóa phím và chuột)" role="img" aria-label="Máy đang khóa">
          <span class="screen-state-icon text-[#9a4a00]" aria-hidden="true">${icon("lock")}</span>
        </div>`;
      }
      if (s.alert) {
        return `<div data-screen-mode="alert-demo" class="${hCls} rounded-lg overflow-hidden border border-[#fdb666] bg-[#fff8ef] flex flex-col">
          <div class="bg-[#fdb666] px-2 py-1 flex items-center justify-between gap-1 text-xs text-[#1e293b] font-bold">
            <span class="truncate">${icon("globe", "ic-sm")} ${escapeHtml(s.appName)}</span>
            <span class="shrink-0" title="${escapeHtml(stateLabel)}" aria-label="${escapeHtml(stateLabel)}" role="img">${icon("alert", "ic-sm")}</span>
          </div>
          <div class="p-2 flex-1 flex flex-col justify-center text-xs">
            <div class="font-bold text-[#9a4a00] truncate">Đã tự đóng &amp; ghi nhật ký</div>
            <div class="text-[#475569] mt-0.5 truncate">${escapeHtml(s.app)}</div>
          </div>
        </div>`;
      }
      return liveDesktopThumbnail(s, large);
    }

    // Nhãn trạng thái bất thường bằng chữ trên thẻ (máy bình thường
    // không thêm chữ để lưới 40 máy không rối). Cam = giơ tay/khóa,
    // đỏ = vi phạm, xám = mất kết nối.
    function cardStateLabel(s) {
      if (s.alert) return { text: s.violationsCount ? `Vi phạm · ${s.violationsCount}` : "Vi phạm", cls: "state-alert" };
      if (s.hand) return { text: "Giơ tay", cls: "state-hand" };
      if (s.locked) return { text: "Đang khóa", cls: "state-locked" };
      if (s.blank) return { text: "Đang che màn", cls: "state-locked" };
      if (s.status === "offline") return { text: "Mất kết nối", cls: "state-offline" };
      return null;
    }
    function cardStateLabelHtml(s) {
      const label = cardStateLabel(s);
      return label
        ? `<span class="card-state-label ${label.cls}" role="img" aria-label="${escapeHtml(label.text)}">${escapeHtml(label.text)}</span>`
        : "";
    }

    function cardStateBadgeHtml(s) {
      if (s.status === "offline" || s.blank) return "";
      const stateLabel = s.locked ? "Máy đang khóa (khóa phím và chuột)"
        : (s.alert ? (s.violationsCount ? `Cảnh báo vi phạm: ${s.violationsCount} lần` : "Máy có cảnh báo") : "");
      if (s.locked) {
        return `<span class="screen-state-badge" title="${escapeHtml(stateLabel)}" aria-label="${escapeHtml(stateLabel)}" role="img">${icon("lock", "ic-sm")}</span>`;
      }
      if (s.alert) {
        return `<span class="screen-state-badge" title="${escapeHtml(stateLabel)}" aria-label="${escapeHtml(stateLabel)}" role="img">${icon("alert", "ic-sm")}${s.violationsCount ? `<span aria-hidden="true">${escapeHtml(s.violationsCount)}</span>` : ""}</span>`;
      }
      return "";
    }

    function cardNumberEditorHtml(s, safeUid, assignedNumber, userName, shownNumber = "") {
      if (editingNumberUid !== s.uid) return "";
      // Prefill with the number currently shown on the card (the saved
      // number, or the number in the layout name when none is saved yet)
      // so the box never opens blank/white with nothing to read.
      const draftNumber = Object.prototype.hasOwnProperty.call(machineNumberDrafts, s.uid)
        ? machineNumberDrafts[s.uid] : (assignedNumber || shownNumber);
      return `<div data-machine-number-editor="1" class="machine-number-editor">
          <input id="machine-number-${safeUid}" type="text" inputmode="numeric" pattern="[0-9]*" maxlength="6"
            value="${escapeHtml(draftNumber)}" placeholder="VD: 07" autocomplete="off"
            data-field="machine-number" data-uid="${safeUid}"
            aria-label="Số máy do giáo viên đặt cho ${escapeHtml(userName)}" />
          <button data-action="save-machine-number" data-uid="${safeUid}" title="${(!liveMode || forceDemoPreview) ? "Demo · dữ liệu giả: lưu số máy mẫu tại chỗ" : "Lưu số máy phía server theo phòng+máy; lần sau tự hiện lại"}">${icon("check", "ic-sm")}Lưu</button>
          <button data-action="cancel-machine-number" data-uid="${safeUid}" class="machine-number-cancel" title="Hủy sửa số máy">${icon("x", "ic-sm")}Hủy</button>
          <span class="machine-number-hint">${assignedNumber ? `Số máy đã lưu${(!liveMode || forceDemoPreview) ? " (mẫu)" : ""}: ${escapeHtml(assignedNumber)} — sửa rồi bấm Lưu` : "Chưa đặt số máy — số trong ô là số trên sơ đồ, bấm Lưu để đặt chính thức"}</span>
        </div>`;
    }

    function cardBadgesHtml(s, safeUid, offline) {
      const collectInfo = collectSummaryInfo(s);
      const items = [...stationSignalBadgeItems(s)];
      if (collectInfo.files || collectInfo.dir) {
        items.push(iconBadge("badge-bubble-on", "download",
          `Đã thu ${collectInfo.files} tệp${collectInfo.bytes ? ` · ${formatBytes(collectInfo.bytes)}` : ""}${collectInfo.dir ? ` · Thư mục lưu: ${collectInfo.dir}` : ""}`,
          collectInfo.files || ""));
      }
      // Mỗi ô tối đa 2 biểu tượng trạng thái nhìn thấy thường trực;
      // phần còn lại (kèm nút hạ tay/trả lời) chỉ hiện khi rê chuột,
      // đưa tiêu điểm vào ô hoặc chọn máy.
      const primary = items.slice(0, 2).join("");
      const extraBadges = items.slice(2).join("");
      const signalActions = hasStudentSignal(s) && !offline ? `
        <span class="station-actions">
          <button data-action="hand-clear" data-uid="${safeUid}" title="Hạ tay và đánh dấu đã xử lý cho máy này" aria-label="Hạ tay và đánh dấu đã xử lý cho máy này">${icon("hand", "ic-sm")}</button>
          ${s.student_message ? `<button data-action="reply-student" data-uid="${safeUid}" title="Trả lời/gửi thông báo cho riêng máy này" aria-label="${s.chat_enabled ? "Trả lời tin nhắn của máy này" : "Gửi thông báo cho riêng máy này"}">${icon(s.chat_enabled ? "reply" : "message", "ic-sm")}</button>` : ""}
        </span>` : "";
      const extra = extraBadges || signalActions
        ? `<span class="card-badges-extra">${extraBadges}${signalActions}</span>` : "";
      return `<span class="card-badges-primary">${primary}</span>${extra}`;
    }

    function cardHTML(s) {
      ensureStationSignals(s);
      const isSel = selectedUids.has(s.uid);
      const safeUid = escapeHtml(s.uid);
      const assignedNumber = machineNumberOf(s);
      const shownNumber = displayMachineNumber(s);
      const userName = cardUserName(s);
      const studentLabel = String(s.student || "").trim();
      const showStudent = studentLabel && studentLabel !== userName
        && !/^\(.*\)$/.test(studentLabel);
      const offline = s.status === "offline";
      const dotCls = offline ? "off" : (s.locked || s.blank ? "lock" : (s.hand || s.alert ? "warn" : ""));
      const numberEditor = cardNumberEditorHtml(s, safeUid, assignedNumber, userName, shownNumber);
      const badgesHtml = cardBadgesHtml(s, safeUid, offline);
      const appOverlay = !offline && s.appName
        ? `<span class="card-overlay-app" title="${escapeHtml(s.app || s.appName)}">${escapeHtml(s.appName)}</span>` : "";
      const editBar = editLayoutMode ? `
        <div data-edit-bar="1" class="pt-1.5 border-t border-dashed border-[#cde3e9] flex flex-wrap items-center justify-between gap-1 text-xs">
          <div class="flex items-center gap-1">
            <span class="cursor-grab text-[#157a94]" title="Kéo để đổi vị trí">${icon("grip", "ic-sm")}</span>
            <input type="text" value="${escapeHtml(s.id)}" data-field="station-label" data-uid="${safeUid}" title="Tên hiển thị trên sơ đồ (số máy sửa bằng nút bút chì)" class="w-20 px-1.5 py-0.5 rounded border border-[#157a94] bg-[#f8fbfc] font-bold text-[#1e293b] text-xs" />
            <select data-field="station-row" data-uid="${safeUid}" class="px-1 py-0.5 rounded border border-[#cde3e9] bg-[#ffffff] text-xs">
              ${rows.map(r => `<option value="${escapeHtml(r)}" ${s.row === r ? "selected" : ""}>${escapeHtml(r)}</option>`).join("")}
            </select>
          </div>
          <div class="flex items-center gap-0.5">
            <button data-action="move-station" data-uid="${safeUid}" data-delta="-1" title="Đưa lên trước" class="icon-btn">${icon("chevron-left", "ic-sm")}</button>
            <button data-action="move-station" data-uid="${safeUid}" data-delta="1" title="Đưa ra sau" class="icon-btn">${icon("chevron-right", "ic-sm")}</button>
            <button data-action="remove-station" data-uid="${safeUid}" title="Xóa máy khỏi sơ đồ" class="icon-btn">${icon("x", "ic-sm")}</button>
          </div>
        </div>
` : "";

      return `<div
        draggable="${editLayoutMode}"
        data-card-uid="${safeUid}"
        aria-selected="${isSel ? "true" : "false"}"
        class="pc-card ${editLayoutMode ? "cursor-grab border-dashed border-[#157a94]" : "cursor-pointer border-[#d9ebf0]"} rounded-lg border ${isSel ? "pc-selected" : ""} ${cardStateLabel(s) ? cardStateLabel(s).cls : ""} bg-[#ffffff]">
        <div class="card-head">
          <input data-slot="checkbox" type="checkbox" ${isSel ? "checked" : ""} data-action="toggle-check" data-uid="${safeUid}" aria-label="Chọn ${escapeHtml(stationNumberLabel(s))} ${escapeHtml(userName)}" class="accent-[#157a94] cursor-pointer shrink-0" />
          <div data-slot="number" class="machine-number-big${assignedNumber ? "" : " unset"}" title="${assignedNumber ? `Số máy đã lưu: ${escapeHtml(assignedNumber)}` : "Chưa đặt số máy; số mờ là số trong tên sơ đồ"}">${escapeHtml(shownNumber)}</div>
          <span data-slot="dot" class="status-dot ${dotCls}" aria-hidden="true" title="${escapeHtml(stationScreenHint(s))}"></span>
          <div class="card-user">
            <div data-slot="user" class="card-user-name" title="${offline && userName === "—" ? "Máy chưa kết nối, chưa có tên user" : `Tên user đăng nhập máy học sinh: ${escapeHtml(userName)}${showStudent ? ` · Học sinh điểm danh: ${escapeHtml(studentLabel)}` : ""}`}">${escapeHtml(userName)}</div>
          </div>
          <button data-action="edit-machine-number" data-uid="${safeUid}" class="icon-btn" title="Sửa số máy (nhập 1 lần, lưu lại cho các lần sau)" aria-label="Sửa số máy">${icon("pencil", "ic-sm")}</button>
          <span data-slot="remote-btn">${!offline ? `<button data-action="open-remote" data-uid="${safeUid}" title="Xem và điều khiển màn hình cỡ lớn" aria-label="Xem và điều khiển màn hình cỡ lớn" class="icon-btn">${icon("search", "ic-sm")}</button>` : ""}</span>
        </div>
        <div data-slot="num-editor">${numberEditor}</div>
        <div class="card-screen-wrap">
          <div data-slot="screen">${screenPreviewHTML(s, false)}</div>
          <span data-slot="state-label">${cardStateLabelHtml(s)}</span>
          <span data-slot="app-overlay">${appOverlay}</span>
          <div data-slot="card-badges" class="station-badges card-overlay-badges">${badgesHtml}</div>
        </div>
        ${editBar}
      </div>`;
    }

    function patchStationCard(cardEl, s) {
      if (!cardEl || !s) return;
      ensureStationSignals(s);
      const isSel = selectedUids.has(s.uid);
      const safeUid = escapeHtml(s.uid);
      const assignedNumber = machineNumberOf(s);
      const shownNumber = displayMachineNumber(s);
      const userName = cardUserName(s);
      const studentLabel = String(s.student || "").trim();
      const showStudent = studentLabel && studentLabel !== userName && !/^\(.*\)$/.test(studentLabel);
      const offline = s.status === "offline";
      const dotCls = offline ? "off" : (s.locked || s.blank ? "lock" : (s.hand || s.alert ? "warn" : ""));

      cardEl.classList.toggle("pc-selected", isSel);
      const stateLabelNow = cardStateLabel(s);
      ["state-alert", "state-hand", "state-locked", "state-offline"].forEach(cls =>
        cardEl.classList.toggle(cls, !!stateLabelNow && stateLabelNow.cls === cls));
      const labelSlot = cardEl.querySelector('[data-slot="state-label"]');
      if (labelSlot) {
        const nextLabel = cardStateLabelHtml(s);
        if (labelSlot.dataset.sig !== nextLabel) {
          labelSlot.innerHTML = nextLabel;
          labelSlot.dataset.sig = nextLabel;
        }
      }
      cardEl.setAttribute("aria-selected", isSel ? "true" : "false");

      const cb = cardEl.querySelector('[data-slot="checkbox"]');
      if (cb) {
        cb.checked = isSel;
        cb.setAttribute("aria-label", `Chọn ${stationNumberLabel(s)} ${userName}`);
      }
      const numEl = cardEl.querySelector('[data-slot="number"]');
      if (numEl) {
        const numCls = `machine-number-big${assignedNumber ? "" : " unset"}`;
        if (numEl.className !== numCls) numEl.className = numCls;
        if (numEl.textContent !== shownNumber) numEl.textContent = shownNumber;
        numEl.title = assignedNumber ? `Số máy đã lưu: ${assignedNumber}` : "Chưa đặt số máy; số mờ là số trong tên sơ đồ";
      }
      const dotEl = cardEl.querySelector('[data-slot="dot"]');
      if (dotEl) {
        const fullDotCls = `status-dot ${dotCls}`;
        if (dotEl.className !== fullDotCls) dotEl.className = fullDotCls;
        dotEl.title = stationScreenHint(s);
      }
      const userEl = cardEl.querySelector('[data-slot="user"]');
      if (userEl) {
        if (userEl.textContent !== userName) userEl.textContent = userName;
        userEl.title = offline && userName === "—"
          ? "Máy chưa kết nối, chưa có tên user"
          : `Tên user đăng nhập máy học sinh: ${userName}${showStudent ? ` · Học sinh điểm danh: ${studentLabel}` : ""}`;
      }
      const remoteSlot = cardEl.querySelector('[data-slot="remote-btn"]');
      if (remoteSlot) {
        const hasBtn = !!remoteSlot.querySelector('[data-action="open-remote"]');
        if (!offline && !hasBtn) {
          remoteSlot.innerHTML = `<button data-action="open-remote" data-uid="${safeUid}" title="Xem và điều khiển màn hình cỡ lớn" aria-label="Xem và điều khiển màn hình cỡ lớn" class="icon-btn">${icon("search", "ic-sm")}</button>`;
        } else if (offline && hasBtn) {
          remoteSlot.innerHTML = "";
        }
      }
      const editorSlot = cardEl.querySelector('[data-slot="num-editor"]');
      if (editorSlot) {
        const wantEditor = editingNumberUid === s.uid;
        const hasEditor = !!editorSlot.querySelector('[data-machine-number-editor]');
        if (wantEditor && !hasEditor) {
          editorSlot.innerHTML = cardNumberEditorHtml(s, safeUid, assignedNumber, userName, shownNumber);
        } else if (!wantEditor && hasEditor) {
          editorSlot.innerHTML = "";
        }
      }

      const screenSlot = cardEl.querySelector('[data-slot="screen"]');
      if (screenSlot) {
        const problem = thumbProblem(s);
        const wantLive = liveMode && !forceDemoPreview && s.status !== "offline"
          && !s.blank && !problem && s.hasThumb && !!s.machineId;
        const existingLive = screenSlot.querySelector('[data-screen-mode="live"]');
        if (wantLive && existingLive && existingLive.dataset.screenMachine === s.machineId) {
          existingLive.classList.toggle("border-[#fdb666]", !!(s.locked || s.alert));
          existingLive.classList.toggle("border-[#cde3e9]", !(s.locked || s.alert));
          const img = existingLive.querySelector('img[data-thumb-machine]');
          if (img) img.dataset.thumbSeq = String(s.thumbSeq || 0);
          const badgeSlot = existingLive.querySelector('[data-slot="state-badge"]');
          if (badgeSlot) {
            const nextBadge = cardStateBadgeHtml(s);
            if (badgeSlot.dataset.sig !== nextBadge) {
              badgeSlot.innerHTML = nextBadge;
              badgeSlot.dataset.sig = nextBadge;
            }
          }
          ThumbQueue.ensure(s, false);
        } else {
          const nextScreenHtml = screenPreviewHTML(s, false);
          if (screenSlot.dataset.sig !== nextScreenHtml) {
            screenSlot.innerHTML = nextScreenHtml;
            screenSlot.dataset.sig = nextScreenHtml;
          }
        }
      }

      const appSlot = cardEl.querySelector('[data-slot="app-overlay"]');
      if (appSlot) {
        const nextApp = !offline && s.appName
          ? `<span class="card-overlay-app" title="${escapeHtml(s.app || s.appName)}">${escapeHtml(s.appName)}</span>` : "";
        if (appSlot.dataset.sig !== nextApp) {
          appSlot.innerHTML = nextApp;
          appSlot.dataset.sig = nextApp;
        }
      }

      const badgesSlot = cardEl.querySelector('[data-slot="card-badges"]');
      if (badgesSlot) {
        const nextBadges = cardBadgesHtml(s, safeUid, offline);
        if (badgesSlot.dataset.sig !== nextBadges) {
          badgesSlot.innerHTML = nextBadges;
          badgesSlot.dataset.sig = nextBadges;
        }
      }
    }

    // Exact chosen column count via inline style (never responsive
    // overrides); the gap shrinks as the column count grows.
    function gridStyleForCols(cols) {
      const gap = cols >= 9 ? 3 : Math.max(4, 12 - cols);
      return `grid-template-columns:repeat(${cols},minmax(0,1fr));gap:${gap}px`;
    }
    // Ước lượng chiều cao lưới cho một số cột: thẻ = đầu thẻ + khung
    // hình 16:9; mỗi dãy cộng thêm hàng tiêu đề dãy. Chọn số cột NHỎ
    // NHẤT (thẻ to nhất) mà tổng chiều cao vẫn vừa vùng lưới.
    function computeFitColsFor(rowCounts, width, height, grouped, large) {
      const counts = (rowCounts || []).filter(n => n > 0);
      if (!counts.length || !(width > 0) || !(height > 0)) return gridCols;
      const overhead = large ? 38 : 28;
      const rowHead = grouped ? 28 : 0;
      for (let cols = GRID_COLS_MIN; cols <= GRID_COLS_MAX; cols++) {
        const gap = cols >= 9 ? 3 : Math.max(4, 12 - cols);
        const colW = (width - (cols - 1) * gap) / cols;
        const cardH = overhead + Math.max(0, colW - 8) * 9 / 16;
        let total = 0;
        counts.forEach((n, i) => {
          const cardRows = Math.ceil(n / cols);
          total += rowHead + cardRows * cardH + (cardRows - 1) * gap;
          if (i > 0) total += 5;
        });
        if (total <= height) return cols;
      }
      return GRID_COLS_MAX;
    }
    function computeFitCols(filtered) {
      const list = Array.isArray(filtered) && filtered.length ? filtered : stations;
      const ms = document.querySelector(".main-scroll");
      const width = ms ? ms.clientWidth - 14 : window.innerWidth - 26;
      const height = ms ? ms.clientHeight - 10 : window.innerHeight - 150;
      const grouped = viewMode === "grouped";
      const rowCounts = grouped
        ? rows.map(r => list.filter(s => s.row === r).length)
        : [list.length];
      return computeFitColsFor(rowCounts, width, height, grouped,
        typeof largeText !== "undefined" && largeText);
    }
    function syncGridColsUI(effectiveCols) {
      const shown = gridAutoFit && effectiveCols ? effectiveCols : gridCols;
      const range = document.getElementById("col-count-range");
      const number = document.getElementById("col-count");
      if (range) range.value = String(shown);
      if (number && document.activeElement !== number) number.value = String(shown);
      const fitBtn = document.getElementById("btn-fit-room");
      if (fitBtn) {
        fitBtn.classList.toggle("active", gridAutoFit);
        fitBtn.setAttribute("aria-pressed", gridAutoFit ? "true" : "false");
        fitBtn.title = gridAutoFit
          ? `Đang vừa cả phòng tự động (${shown} cột) — kéo thanh trượt số cột để chỉnh tay`
          : "Vừa cả phòng: tự chọn số cột theo số máy và chiều cao màn hình để 32–40 máy hiện trọn không cuộn ở 1366×768";
      }
    }
    function setGridCols(value) {
      if (value === "" || value === null || value === undefined) { syncGridColsUI(); return; }
      gridCols = clampGridCols(value);
      gridAutoFit = false;
      try {
        localStorage.setItem(GRID_COLS_KEY, String(gridCols));
        localStorage.setItem(GRID_FIT_KEY, "manual");
      } catch (e) {}
      syncGridColsUI();
      renderGrid();
    }
    function fitWholeRoom() {
      gridAutoFit = true;
      try { localStorage.setItem(GRID_FIT_KEY, "auto"); } catch (e) {}
      renderGrid();
      const ms = document.querySelector(".main-scroll");
      if (ms) ms.scrollTop = 0;
    }
    function fitFortyMachines() {
      setViewMode("grouped");
      setGridCols(10);
      const ms = document.querySelector(".main-scroll");
      if (ms) ms.scrollTop = 0;
    }
    function syncGridColsInput(value) {
      const n = Number(value);
      if (Number.isInteger(n) && n >= GRID_COLS_MIN && n <= GRID_COLS_MAX) setGridCols(n);
    }

    function renderGrid() {
      const checked = Array.from(document.querySelectorAll(".status-filter:checked")).map(i => i.value);
      const rowVal = document.getElementById("row-select").value || "all";
      const root = document.getElementById("pc-grid-root");

      if (liveMode && !forceDemoPreview && stations.length === 0) {
        document.getElementById("grid-count").textContent = "Đang hiện 0/0 máy";
        updateFilterUI(0, checked, rowVal);
        const roomName = (serverInfo && serverInfo.room_name) || "";
        const firewallHint = currentFirewallState && currentFirewallState !== "ok"
          ? `<p class="text-[#9a4a00] font-semibold max-w-xl mx-auto">${icon("alert", "ic-sm")} ${escapeHtml(currentFirewallMessage)} Bấm <strong>Cài đặt &gt; Sửa tường lửa</strong> (Yes nếu Windows hỏi UAC), rồi thử lại trên máy học sinh.</p>`
          : `<p class="text-[#475569] max-w-xl mx-auto">Máy học sinh dò thấy phòng, nhập đúng mã mà vẫn không hiện: bấm <strong>Cài đặt &gt; Sửa tường lửa</strong>, bấm Yes khi Windows hỏi quyền (UAC), rồi thử lại.</p>`;
        const emptyHtml = `<div class="rounded-xl border-2 border-dashed border-[#a6d9e5] bg-[#f8fbfc] p-6 text-center space-y-2.5 text-xs">
          <div class="text-sm font-bold text-[#136c82]">${icon("wifi")} Server đã sẵn sàng — đang chờ máy học sinh kết nối</div>
          <p class="text-[#475569] max-w-xl mx-auto">Trên máy học sinh: mở <code>CaiDat_QLPM_AI.exe</code>, <strong>Quét phòng</strong>, chọn phòng${roomName ? ` <strong>${escapeHtml(roomName)}</strong>` : " của thầy"}, nhập <strong>mã phòng</strong>, <strong>Kiểm tra kết nối</strong> rồi <strong>Cài đặt</strong>.</p>
          ${firewallHint}
          <div class="pt-1 flex justify-center gap-2">
            <button data-action="poll-live" title="Quét lại kết nối máy học sinh trong cả phòng ngay" class="ribbon-btn px-3 py-1.5 rounded-lg bg-[#157a94] text-[#ffffff] font-bold cursor-pointer">${icon("refresh")}Quét lại ngay</button>
            <button data-action="firewall-repair" title="Mở cổng điều khiển trên tường lửa Windows của máy giáo viên (bấm Yes nếu Windows hỏi UAC)" class="ribbon-btn px-3 py-1.5 rounded-lg bg-[#fdb666] text-[#1e293b] font-bold cursor-pointer">${icon("shield")}Sửa tường lửa</button>
            <button data-action="demo-preview" title="Xem thử Demo · 40 máy mẫu (4 dãy x 10): cùng giao diện thật, chỉ khác dữ liệu giả, lệnh chỉ mô phỏng" class="ribbon-btn px-3 py-1.5 rounded-lg bg-[#ffd467] text-[#1e293b] font-bold cursor-pointer">${icon("apps")}Xem thử Demo · 40 máy mẫu</button>
          </div>
        </div>`;
        if (emptyHtml !== lastGridHtml || !root.querySelector('[data-action="poll-live"]')) {
          root.innerHTML = emptyHtml;
          lastGridHtml = emptyHtml;
          lastGridStructureKey = "";
        }
        updateKPIs();
        renderInspector();
        return;
      }

      const filtered = stations.filter(s => {
        if (rowVal !== "all" && s.row !== rowVal) return false;
        if (checked.length === 0) return true;
        ensureStationSignals(s);
        return (
          (checked.includes("online") && s.status !== "offline" && !s.locked && !s.blank && !s.hand && !s.alert) ||
          (checked.includes("hand") && s.hand) ||
          (checked.includes("chat") && s.chat_enabled) ||
          (checked.includes("bubble") && s.bubble_enabled) ||
          (checked.includes("checkin") && s.checkin_pending) ||
          (checked.includes("message") && !!s.student_message) ||
          (checked.includes("alert") && s.alert) ||
          (checked.includes("locked") && (s.locked || s.blank))
        );
      });

      const cols = typeof effectiveGridCols === "function" ? effectiveGridCols(filtered) : gridCols;
      if (root) root.dataset.cols = String(cols);
      syncGridColsUI(cols);
      const filterName = checked.includes("alert") ? "Cảnh báo"
        : checked.includes("hand") ? "Giơ tay" : "";
      document.getElementById("grid-count").textContent = filterName
        ? `${filterName}: đang hiện ${filtered.length}/${stations.length} máy`
        : `Đang hiện ${filtered.length}/${stations.length} máy`;
      updateFilterUI(filtered.length, checked, rowVal);
      const visibleRows = viewMode === "grouped" ? (rowVal === "all" ? rows : rows.filter(r => r === rowVal)) : [];
      const structureKey = JSON.stringify({
        viewMode,
        editLayoutMode,
        cols,
        mobile: typeof isMobileViewport === "function" && isMobileViewport(),
        rows: visibleRows,
        items: filtered.map(s => `${s.row}:${s.uid}`),
      });

      if (!editLayoutMode && structureKey === lastGridStructureKey && root) {
        let allPresent = true;
        for (let i = 0; i < filtered.length; i++) {
          const s = filtered[i];
          const cardEl = root.querySelector(`[data-card-uid="${CSS.escape(s.uid)}"]`);
          if (!cardEl) {
            allPresent = false;
            break;
          }
          patchStationCard(cardEl, s);
        }
        if (allPresent) {
          updateKPIs();
          renderInspector();
          refreshHoverPreview();
          return;
        }
      }

      let gridHtml;
      if (viewMode === "grouped") {
        gridHtml = visibleRows.map(r => {
          const rowStations = filtered.filter(s => s.row === r);
          const safeRow = escapeHtml(r);
          return `<div data-row-container="${safeRow}" class="rounded-lg border border-[#e2eef1] bg-[#f8fbfc]/80" style="padding:4px;display:flex;flex-direction:column;gap:3px">
            <div class="flex items-center justify-between" style="font-size:11px;line-height:1.2">
              <div class="flex items-center" style="gap:6px">
                <span class="rounded bg-[#157a94] text-[#ffffff] font-bold" style="padding:1px 6px">${safeRow}</span>
                <span class="text-[#64748b]">${rowStations.length} máy</span>
                <button data-action="select-row" data-row="${safeRow}" title="Chọn tất cả máy trực tuyến trong ${safeRow} (giữ Ctrl khi bấm để cộng thêm vào lựa chọn hiện tại)" class="rounded bg-[#e9f2f6] text-[#136c82] font-semibold cursor-pointer" style="padding:1px 6px">Chọn dãy</button>
              </div>
              ${editLayoutMode ? `<span class="text-[#157a94] font-medium">Thả thẻ máy vào đây để chuyển sang ${safeRow}</span>` : ""}
            </div>
            ${rowStations.length
              ? `<div class="pc-grid" style="${gridStyleForCols(cols)}">${rowStations.map(s => cardHTML(s)).join("")}</div>`
              : `<div class="text-center text-[#64748b] border border-dashed border-[#cde3e9] rounded-lg" style="padding:6px;font-size:11px">Chưa có máy nào trong ${safeRow}</div>`
            }
          </div>`;
        }).join("");
      } else {
        gridHtml = `<div class="pc-grid" style="${gridStyleForCols(cols)}">${filtered.map(s => cardHTML(s)).join("")}</div>`;
      }
      if (gridHtml !== lastGridHtml || structureKey !== lastGridStructureKey) {
        const active = document.activeElement;
        const editingNumber = active && active.dataset && active.dataset.field === "machine-number"
          ? { uid: active.dataset.uid, start: active.selectionStart, end: active.selectionEnd }
          : null;
        root.innerHTML = gridHtml;
        lastGridHtml = gridHtml;
        lastGridStructureKey = structureKey;
        if (editingNumber && editingNumber.uid) {
          const input = root.querySelector(
`[data-field="machine-number"][data-uid="${CSS.escape(editingNumber.uid)}"]`);
          if (input) {
            input.focus();
            try { input.setSelectionRange(editingNumber.start, editingNumber.end); } catch (e) {}
          }
        }
      }

      updateKPIs();
      renderInspector();
      // Keep an open "App đang mở" panel in step with the grid in both
      // Live (each poll) and Demo (selection/filter changes re-render).
      const appsPanel = document.getElementById("apps-panel");
      if (appsPanel && !appsPanel.classList.contains("hidden")
          && typeof renderAppsPanel === "function") renderAppsPanel();
      refreshHoverPreview();
    }

    function updateKPIs() {
      const online = stations.filter(s => s.status !== "offline");
      const hands = online.filter(s => s.hand);
      const alerts = online.filter(s => s.alert);
      const locked = online.filter(s => s.locked || s.blank);
      const submitted = online.filter(s => s.submitted);

      document.getElementById("kpi-online").textContent = `${online.length}/${stations.length} máy`;
      document.getElementById("kpi-hand").textContent = hands.length;
      document.getElementById("kpi-alert").textContent = alerts.length;
      document.getElementById("kpi-locked").textContent = locked.length;
      document.getElementById("kpi-submitted").textContent = `${submitted.length}/${online.length}`;

      const usbBadge = document.getElementById("kpi-usb-badge");
      if (usbBadge) {
        const usbReported = online.filter(st => st.usb_locked !== null && st.usb_locked !== undefined);
        const usbLockedCount = usbReported.filter(st => st.usb_locked === true).length;
        const usbErrors = online.filter(st => st.usb_lock_error).length;
        usbBadge.textContent = !online.length ? "USB: —"
          : usbErrors ? `USB lỗi ${usbErrors} máy`
          : usbReported.length ? `USB khóa ${usbLockedCount}/${online.length}`
          : "USB: chưa rõ";
        usbBadge.className = "detail-kpi";
        usbBadge.title = "Số máy trực tuyến đang khóa cổng USB lưu trữ / tổng số máy trực tuyến (khóa/mở ở menu Khóa)";
      }
      const signals = document.getElementById("kpi-signals");
      if (signals) {
        online.forEach(ensureStationSignals);
        signals.textContent = [
          online.filter(s => s.chat_enabled).length,
          online.filter(s => s.student_message).length
        ].join("·");
      }
      updateSelectionUI();
    }

    const FILTER_LABELS = { online: "Bình thường", hand: "Giơ tay", alert: "Cảnh báo",
      locked: "Đang khóa", chat: "Giao tiếp mở", bubble: "Bong bóng",
      checkin: "Chờ điểm danh", message: "Có tin nhắn" };
    function updateFilterUI(shownCount, checked, rowVal) {
      const handBtn = document.getElementById("btn-filter-hand");
      const alertBtn = document.getElementById("btn-filter-alert");
      if (handBtn) {
        handBtn.classList.toggle("filter-on", checked.includes("hand"));
        handBtn.setAttribute("aria-pressed", checked.includes("hand") ? "true" : "false");
      }
      if (alertBtn) {
        alertBtn.classList.toggle("filter-on", checked.includes("alert"));
        alertBtn.setAttribute("aria-pressed", checked.includes("alert") ? "true" : "false");
      }
      const box = document.getElementById("filter-status");
      const text = document.getElementById("filter-status-text");
      if (!box || !text) return;
      const names = checked.map(k => FILTER_LABELS[k] || k);
      if (rowVal && rowVal !== "all") names.push(rowVal);
      box.classList.toggle("hidden", names.length === 0);
      if (names.length) {
        text.textContent = `Đang lọc ${names.join(", ")}: hiện ${shownCount}/${stations.length} máy`;
      }
    }

    function quickFilter(statusKey) {
      document.querySelectorAll(".status-filter").forEach(i => {
        i.checked = i.value === statusKey ? !i.checked : false;
      });
      renderGrid();
    }

    function clearFilters() {
      document.querySelectorAll(".status-filter").forEach(i => i.checked = false);
      document.getElementById("row-select").value = "all";
      renderGrid();
    }

    function selectStation(uid, ev) {
      const s = stations.find(x => x.uid === uid);
      if (!s) return;
      inspectedUid = uid;
      inspectedId = s.id;
      if (ev && ev.shiftKey && lastClickedUid && lastClickedUid !== uid) {
        const from = stations.findIndex(x => x.uid === lastClickedUid);
        const to = stations.findIndex(x => x.uid === uid);
        if (from >= 0 && to >= 0) {
          selectAllExplicit = false;
          const [a, b] = from < to ? [from, to] : [to, from];
          stations.slice(a, b + 1).forEach(item => selectedUids.add(item.uid));
        }
      } else if (ev && (ev.ctrlKey || ev.metaKey)) {
        selectAllExplicit = false;
        if (selectedUids.has(uid)) selectedUids.delete(uid);
        else selectedUids.add(uid);
        lastClickedUid = uid;
      } else if (typeof isMobileViewport === "function" && isMobileViewport() && !editLayoutMode) {
        selectedUids = new Set([uid]);
        selectAllExplicit = false;
        lastClickedUid = uid;
        renderGrid();
        if (s.status !== "offline") openRemoteModal(uid, false);
        return;
      } else if (!editLayoutMode) {
        // Plain click: an unselected machine becomes the only selection;
        // clicking the sole selected machine again deselects it. Clicking
        // a machine inside a multi-selection narrows to just that machine.
        // Whole-room scope stays the explicit no-selection / select-all
        // state shown in the ribbon.
        if (selectedUids.size === 1 && selectedUids.has(uid)) selectedUids = new Set();
        else selectedUids = new Set([uid]);
        selectAllExplicit = false;
        lastClickedUid = uid;
      }
      renderGrid();
    }

    // Double-click fires two plain clicks first (select, then toggle off),
    // so restore the machine as selected/inspected before opening HD:
    // the HD view must never end with its machine deselected.
    function ensureDblclickSelection(uid, ev) {
      const s = stations.find(x => x.uid === uid);
      if (!s) return;
      inspectedUid = uid;
      inspectedId = s.id;
      lastClickedUid = uid;
      if (ev && (ev.ctrlKey || ev.metaKey)) selectedUids.add(uid);
      else if (!(ev && ev.shiftKey && selectedUids.has(uid))) selectedUids = new Set([uid]);
      selectAllExplicit = false;
      renderGrid();
    }

    function toggleCheck(uid, ev) {
      ev.stopPropagation();
      selectAllExplicit = false;
      const s = stations.find(x => x.uid === uid);
      if (s) { inspectedUid = uid; inspectedId = s.id; }
      if (selectedUids.has(uid)) selectedUids.delete(uid);
      else selectedUids.add(uid);
      lastClickedUid = uid;
      renderGrid();
    }

    function toggleSelectAll() {
      const online = stations.filter(s => s.status !== "offline");
      if (selectAllExplicit || (selectedUids.size === online.length && online.length > 0)) {
        selectedUids.clear();
        selectAllExplicit = false;
        lastClickedUid = "";
        inspectedUid = "";
        inspectedId = "";
      } else {
        selectedUids = new Set(online.map(s => s.uid));
        // Explicit "select all": commands send targets=all.
        selectAllExplicit = true;
      }
      renderGrid();
    }

    function getTargetStations() {
      if (selectedUids.size > 0) return stations.filter(s => selectedUids.has(s.uid) && s.status !== "offline");
      return stations.filter(s => s.status !== "offline");
    }

    function renderInspector() {
      // No fallback to stations[0]: with nothing inspected the panel
      // says so instead of showing a machine the teacher never chose.
      const s = stations.find(x => x.uid === inspectedUid);
      const inspBox = document.getElementById("insp-screen");
      if (!s) {
        document.getElementById("insp-id").textContent = "—";
        const nameInput = document.getElementById("insp-student-name");
        if (nameInput && document.activeElement !== nameInput) nameInput.value = "";
        if (lastInspectorSig !== "__empty__") {
          lastInspectorSig = "__empty__";
          inspBox.innerHTML = `<div class="text-xs text-[#64748b] text-center py-4">Chưa chọn máy nào — nhấp một thẻ máy trên lưới để xem chi tiết</div>`;
        }
        return;
      }
      ensureStationSignals(s);
      inspectedId = s.id;
      document.getElementById("insp-id").textContent = (!liveMode || forceDemoPreview)
        ? `${stationNumberLabel(s)} · Demo` : stationNumberLabel(s);
      const inspNameInput = document.getElementById("insp-student-name");
      if (inspNameInput && document.activeElement !== inspNameInput) {
        const rawStudent = String(s.student || "").trim();
        inspNameInput.value = rawStudent && !/^\(.*\)$/.test(rawStudent) ? rawStudent : "";
      }
      const problem = thumbProblem(s);
      const isLiveThumb = Boolean(
        liveMode && !forceDemoPreview && s.status !== "offline" && !s.blank && !problem && s.hasThumb && s.machineId
      );
      const inspUser = stationDisplayName(s);
      const inspStudent = String(s.student || "").trim();
      const techParts = [s.hostname, s.machineId, s.peerAddr, s.mac]
        .map(v => String(v || "").trim()).filter((v, i, a) => v && a.indexOf(v) === i);
      const badgesHtml = stationSignalBadges(s);
      const usbText = usbStatusText(s);
      const collectInfo = collectSummaryInfo(s);
      const sig = JSON.stringify({
        uid: s.uid,
        id: s.id,
        num: displayMachineNumber(s),
        hasNum: Boolean(machineNumberOf(s)),
        user: inspUser,
        row: s.row,
        student: inspStudent,
        tech: techParts,
        bubble: Boolean(s.bubble_enabled),
        bubbleLocked: Boolean(s.bubble_locked),
        chat: Boolean(s.chat_enabled),
        hand: Boolean(s.hand),
        usb: usbText,
        badges: badgesHtml,
        msg: s.student_message || "",
        collect: collectInfo,
        status: s.status,
        blank: Boolean(s.blank),
        locked: Boolean(s.locked),
        alert: Boolean(s.alert),
        violations: Number(s.violationsCount || 0),
        liveMode: Boolean(liveMode),
        demo: Boolean(forceDemoPreview),
        problem,
        hasThumb: Boolean(s.hasThumb),
        thumbFormat: s.thumbFormat || "",
        seqKey: isLiveThumb ? "live" : Number(s.thumbSeq || 0),
        appName: s.appName || "",
        app: s.app || "",
        runningApps: s.runningApps || [],
        cpu: s.cpu,
        ram: s.ram,
        submitted: Boolean(s.submitted),
      });
      if (sig === lastInspectorSig && inspBox.children.length > 0) {
        if (isLiveThumb) ThumbQueue.ensure(s, false);
        return;
      }
      lastInspectorSig = sig;
      const appList = s.runningApps.length
        ? s.runningApps.map(a => `<span class="px-1.5 py-0.5 rounded bg-[#ffffff] border border-[#d9ebf0] text-[#334155]">${escapeHtml(a)}</span>`).join("")
        : `<span class="text-[#64748b]">Không có ứng dụng</span>`;
      const netMeta = techParts.length
        ? `<div class="text-[11px] font-mono text-[#64748b] break-all" title="Tên máy / mã máy / IP / MAC">${escapeHtml(techParts.join(" · "))}</div>`
        : "";
      const inspStudentLine = inspStudent && inspStudent !== inspUser && !/^\(.*\)$/.test(inspStudent)
        ? `<div class="text-xs text-[#475569]">Học sinh điểm danh: <strong>${escapeHtml(inspStudent)}</strong></div>` : "";
      inspBox.innerHTML = `
        <div class="flex items-center justify-between text-xs">
          <span class="font-bold text-[#1e293b] truncate" title="Tên user đăng nhập máy học sinh">${icon("user", "ic-sm")} ${escapeHtml(inspUser)}</span>
          <span class="text-[#157a94] font-semibold shrink-0">${escapeHtml(s.row)}</span>
        </div>
        ${inspStudentLine}
        ${netMeta}
        <div class="text-xs text-[#475569]">Số máy: <strong class="text-[#0f4c5c]">${escapeHtml(displayMachineNumber(s))}</strong>${machineNumberOf(s) ? "" : " (chưa đặt)"} · Bong bóng: <strong>${s.bubble_enabled ? `bật${s.bubble_locked ? " (đã khóa)" : ""}` : "tắt"}</strong> · Giao tiếp: <strong>${s.chat_enabled ? "mở" : "đóng (mặc định)"}</strong>${s.hand ? " · Đang giơ tay" : ""}<br>${escapeHtml(usbText)}</div>
        <div class="station-badges">${badgesHtml}</div>
        ${s.student_message ? `<div class="student-message"><strong>Tin nhắn mới:</strong> ${escapeHtml(s.student_message)}</div>` : ""}
        ${collectInfo.files || collectInfo.dir ? `<div class="text-xs text-[#475569]">${icon("download", "ic-sm")} Bài đã thu: ${collectInfo.files} tệp${collectInfo.bytes ? ` · ${escapeHtml(formatBytes(collectInfo.bytes))}` : ""}${collectInfo.dir ? `<br><code>${escapeHtml(collectInfo.dir)}</code>` : ""}</div>` : ""}
        <div data-inspector-uid="${escapeHtml(s.uid)}" class="cursor-pointer">${screenPreviewHTML(s, false)}</div>
        <div class="space-y-1 text-xs">
          <div class="text-[#64748b] font-semibold">Ứng dụng đang mở:</div>
          <div class="flex flex-wrap gap-1">${appList}</div>
        </div>
        <div class="grid grid-cols-3 gap-1.5 text-xs">
          <div class="p-1 rounded bg-[#ffffff] border border-[#e2eef1] text-center"><div class="text-[#64748b]">CPU</div><div class="font-bold">${s.cpu}%</div></div>
          <div class="p-1 rounded bg-[#ffffff] border border-[#e2eef1] text-center"><div class="text-[#64748b]">RAM</div><div class="font-bold">${s.ram}%</div></div>
          <div class="p-1 rounded bg-[#ffffff] border border-[#e2eef1] text-center"><div class="text-[#64748b]">Bài</div><div class="font-bold ${s.submitted ? "text-[#157a94]" : "text-[#b45309]"}">${s.submitted ? "Đã nộp" : "Chưa"}</div></div>
        </div>
`;
    }

    let remoteLastAppsHtml = "";
    let remoteLastMoveAt = 0;
    let remoteMoveTimer = null;
    let remotePendingMove = null;
    let remotePointerDown = false;
    let remoteLastInputErrorAt = 0;
    const remoteTextKeysDown = new Set();

    function isEditableTarget(target) {
      if (!target) return false;
      const el = target.nodeType === 1 || typeof target.closest === "function" ? target : target.parentElement;
      if (!el) return false;
      return !!el.closest("input, textarea, select, [contenteditable='true'], [contenteditable='']");
    }


    // === Hover preview: dwell ~300ms on a card -> 16:9 preview, taller
    // than the old 50vw x 50vh box but still about 1/4 of the screen ====
    // The grid thumbnail is only 320x180, so blowing it up to ~1/4 of the
    // teacher screen looked very blurry. There is no separate HD image
    // endpoint: HD is the same /api/thumb/<id> picture after switching
    // that ONE machine to stream-mode=hd (1280x720, q72, 700ms — the
    // mode the Điều khiển HD modal uses). Hover therefore requests HD
    // for the hovered machine only and restores thumb mode when the
    // preview closes, unless the remote modal / a student-broadcast
    // source already owns HD for that machine (then it is left alone).
    let hoverUid = "";
    let hoverVisibleUid = "";
    let hoverShowTimer = null;
    let hoverHideTimer = null;
    let hoverPreviewHtml = "";
    let hoverHdMachineId = ""; // machine WE switched to HD for hover
    let hoverPollTimer = null;
    let hoverPollInFlight = false;

    function hoverHdOwnedElsewhere(machineId) {
      if (!machineId) return false;
      if (typeof remoteMachineId !== "undefined" && remoteMachineId === machineId) return true;
      return typeof broadcastStatus !== "undefined" && !!broadcastStatus.active
        && broadcastStatus.source_machine_id === machineId;
    }

    function releaseHoverHd() {
      const machineId = hoverHdMachineId;
      hoverHdMachineId = "";
      if (!machineId || !liveMode || forceDemoPreview) return;
      // Remote modal / broadcast source took the machine over: they own
      // restoring thumb mode, downgrading here would blur them.
      if (hoverHdOwnedElsewhere(machineId)) return;
      postApi(`/api/action/stream-mode?mode=thumb&targets=${encodeURIComponent(machineId)}`)
        .catch(() => {});
    }

    function requestHoverHd(station) {
      if (!liveMode || forceDemoPreview || !station
          || station.status === "offline" || !station.machineId) {
        releaseHoverHd();
        return;
      }
      const machineId = station.machineId;
      if (hoverHdMachineId === machineId) return;
      releaseHoverHd(); // restore the previously hovered machine first
      ThumbQueue.ensure(station, true); // current frame first, HD next
      if (hoverHdOwnedElsewhere(machineId)) return; // already HD
      hoverHdMachineId = machineId;
      postApi(`/api/action/stream-mode?mode=hd&targets=${encodeURIComponent(machineId)}`)
        .catch(() => { if (hoverHdMachineId === machineId) hoverHdMachineId = ""; });
    }

    // While the preview is up, refresh just that machine (~0.9s) instead
    // of waiting for the 2.5s whole-room poll, so the HD frame that the
    // agent sends right after stream-mode=hd appears promptly.
    function startHoverPoll() {
      if (hoverPollTimer || !liveMode || forceDemoPreview) return;
      hoverPollTimer = setInterval(async () => {
        if (!hoverVisibleUid || hoverPollInFlight || !liveMode || forceDemoPreview) return;
        const station = stations.find(st => st.uid === hoverVisibleUid);
        if (!station || !station.machineId || station.status === "offline") return;
        hoverPollInFlight = true;
        const epoch = roomSwitchEpoch;
        try {
          const snap = await fetchJsonWithTimeout(
            `${API_BASE}/api/station/${encodeURIComponent(station.machineId)}`, 2000);
          if (epoch !== roomSwitchEpoch || hoverVisibleUid !== station.uid) return;
          if (typeof applySingleLiveStation === "function" && applySingleLiveStation(snap)) {
            ThumbQueue.ensure(station, true);
            refreshHoverPreview();
          }
        } catch (e) { /* next tick / room poll retries */ }
        finally { hoverPollInFlight = false; }
      }, 900);
    }

    function stopHoverPoll() {
      if (hoverPollTimer) { clearInterval(hoverPollTimer); hoverPollTimer = null; }
    }

    function hoverPreviewBlocked() {
      if (editLayoutMode || editingNumberUid) return true;
      if (document.querySelector(".menu-panel:not(.hidden)")) return true;
      if (["remote-modal", "launch-fleet-modal", "communication-panel",
           "rules-panel", "attendance-panel", "rooms-panel"]
          .some(id => {
            const el = document.getElementById(id);
            return el && !el.classList.contains("hidden");
          })) return true;
      return false;
    }

    function hideHoverPreview() {
      if (hoverShowTimer) { clearTimeout(hoverShowTimer); hoverShowTimer = null; }
      if (hoverHideTimer) { clearTimeout(hoverHideTimer); hoverHideTimer = null; }
      stopHoverPoll();
      releaseHoverHd();
      hoverUid = "";
      hoverVisibleUid = "";
      hoverPreviewHtml = "";
      const box = document.getElementById("hover-preview");
      if (box) box.classList.remove("show");
    }

    function positionHoverPreview(card) {
      const box = document.getElementById("hover-preview");
      if (!box || !card) return;
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const rect = card.getBoundingClientRect();
      const bar = document.querySelector(".commandbar");
      const minTop = (bar ? bar.getBoundingClientRect().bottom : 0) + 8;
      // Size from the student screen's 16:9 shape: solve for the screen
      // width whose whole preview box (screen + head + padding) covers
      // about 1/4 of the teacher screen, then clamp so the box always
      // fits under the command bar and inside the viewport. This makes
      // the preview taller than the old 50vh box with no letterbox bars.
      const head = box.querySelector(".hover-preview-head");
      const overhead = (head ? head.offsetHeight : 40) + 22; // padding + gap
      const targetArea = vw * vh * 0.25;
      // (screenW + 16) * (screenW * 9/16 + overhead) = targetArea
      const a = 9 / 16;
      const b = overhead + 9;
      const c = 16 * overhead - targetArea;
      let screenW = (-b + Math.sqrt(Math.max(0, b * b - 4 * a * c))) / (2 * a);
      const maxBoxW = Math.min(vw * 0.56, vw - 16);
      const maxBoxH = vh - minTop - 8;
      // Never wider than the HD source (1280px): upscaling past the
      // native resolution only adds blur, e.g. on a 4K teacher screen.
      screenW = Math.min(screenW, maxBoxW - 16, (maxBoxH - overhead) * 16 / 9, 1280);
      screenW = Math.max(240, screenW);
      // Final safety clamp for very small windows: fitting wins.
      screenW = Math.min(screenW, Math.max(160, vw - 32), Math.max(160, (vh - minTop - 8 - overhead) * 16 / 9));
      const w = Math.round(screenW + 16);
      const h = Math.round(screenW * 9 / 16 + overhead);
      box.style.width = `${w}px`;
      box.style.height = `${h}px`;
      // Preview occupies the opposite half from the hovered card and
      // never covers the banner / command bar. It is position:fixed, so
      // the grid underneath never moves.
      const left = rect.left + rect.width / 2 < vw / 2
        ? vw - w - 8
        : 8;
      let top = rect.top + rect.height / 2 - h / 2;
      top = Math.max(minTop, Math.min(top, vh - h - 8));
      if (top < minTop) top = minTop;
      box.style.left = `${Math.round(Math.max(8, Math.min(left, vw - w - 8)))}px`;
      box.style.top = `${Math.round(top)}px`;
    }

    function showHoverPreview(uid) {
      const box = document.getElementById("hover-preview");
      const station = stations.find(st => st.uid === uid);
      const card = document.querySelector(`[data-card-uid="${CSS.escape(uid)}"]`);
      if (!box || !station || !card || hoverPreviewBlocked()) {
        hideHoverPreview();
        return;
      }
      ensureStationSignals(station);
      const statusText = stationStatusText(station);
      const statusIcon = station.blank ? "eye-off" : station.locked ? "lock"
        : station.hand ? "hand" : station.alert ? "alert" : "";
      const meta = [(!liveMode || forceDemoPreview) ? "Demo · dữ liệu giả" : "", station.row,
        station.status === "offline" ? "" : (station.appName || ""), usbStatusText(station),
        liveMode && !forceDemoPreview && station.status !== "offline" && station.machineId
          ? "ảnh HD 1280×720" : ""]
        .filter(Boolean).join(" · ");
      const hoverUser = cardUserName(station);
      const html = `
        <div class="hover-preview-head">
          <div class="hover-preview-num" title="Số máy">${escapeHtml(displayMachineNumber(station))}</div>
          <div style="min-width:0;flex:1">
            <div class="hover-preview-user" title="${escapeHtml(hoverUser)}">${escapeHtml(hoverUser)}</div>
            <div class="hover-preview-meta" title="${escapeHtml(meta)}">${escapeHtml(meta)}</div>
          </div>
          ${statusText && statusIcon ? iconBadge(station.locked || station.blank ? "badge-locked" : "badge-hand", statusIcon, `${statusText} — ${stationScreenHint(station)}`) : ""}
        </div>
        <div class="hover-preview-screen">${screenPreviewHTML(station, true)}</div>`;
      if (html !== hoverPreviewHtml) {
        box.innerHTML = html;
        hoverPreviewHtml = html;
      }
      hoverVisibleUid = uid;
      box.classList.add("show");
      positionHoverPreview(card);
      requestHoverHd(station);
      startHoverPoll();
    }

    function refreshHoverPreview() {
      if (!hoverVisibleUid) return;
      if (hoverPreviewBlocked() ||
          !stations.some(st => st.uid === hoverVisibleUid) ||
          !document.querySelector(`[data-card-uid="${CSS.escape(hoverVisibleUid)}"]`)) {
        hideHoverPreview();
        return;
      }
      showHoverPreview(hoverVisibleUid);
    }

    function scheduleHoverPreview(uid) {
      if (hoverShowTimer) clearTimeout(hoverShowTimer);
      hoverShowTimer = setTimeout(() => {
        hoverShowTimer = null;
        if (hoverUid === uid) showHoverPreview(uid);
      }, 300);
    }

    function bindHoverPreview() {
      const root = document.getElementById("pc-grid-root");
      if (!root || root.dataset.hoverBound) return;
      root.dataset.hoverBound = "1";
      root.addEventListener("pointerover", (ev) => {
        if (ev.pointerType !== "mouse") return;
        const card = ev.target.closest ? ev.target.closest("[data-card-uid]") : null;
        if (!card) return;
        const uid = card.dataset.cardUid;
        if (uid === hoverUid) {
          // Same card (e.g. grid re-rendered under the pointer): keep it.
          if (hoverHideTimer) { clearTimeout(hoverHideTimer); hoverHideTimer = null; }
          return;
        }
        hoverUid = uid;
        if (hoverHideTimer) { clearTimeout(hoverHideTimer); hoverHideTimer = null; }
        if (hoverVisibleUid && hoverVisibleUid !== uid) {
          hoverVisibleUid = "";
          hoverPreviewHtml = "";
          stopHoverPoll();
          releaseHoverHd();
          const box = document.getElementById("hover-preview");
          if (box) box.classList.remove("show");
        }
        scheduleHoverPreview(uid);
      });
      root.addEventListener("pointerout", (ev) => {
        if (ev.pointerType !== "mouse") return;
        const card = ev.target.closest ? ev.target.closest("[data-card-uid]") : null;
        if (!card) return;
        if (ev.relatedTarget && card.contains(ev.relatedTarget)) return;
        if (card.dataset.cardUid !== hoverUid) return;
        if (hoverShowTimer) { clearTimeout(hoverShowTimer); hoverShowTimer = null; }
        // Short grace period so a poll re-render under the pointer does
        // not flicker the preview away and back.
        if (hoverHideTimer) clearTimeout(hoverHideTimer);
        hoverHideTimer = setTimeout(() => { hoverHideTimer = null; hideHoverPreview(); }, 140);
      });
      // Selecting / rubber-band dragging: preview must not get in the way.
      root.addEventListener("pointerdown", () => hideHoverPreview());
      window.addEventListener("pointerup", (ev) => {
        if (ev.pointerType !== "mouse") return;
        if (!ev.target || !ev.target.closest || !ev.target.closest("#pc-grid-root")) return;
        setTimeout(() => {
          const el = document.elementFromPoint(ev.clientX, ev.clientY);
          const card = el && el.closest ? el.closest("[data-card-uid]") : null;
          if (card && !hoverPreviewBlocked()) {
            hoverUid = card.dataset.cardUid;
            scheduleHoverPreview(hoverUid);
          }
        }, 60);
      });
      const scroller = document.querySelector(".main-scroll");
      if (scroller) scroller.addEventListener("scroll", () => hideHoverPreview(), { passive: true });
      window.addEventListener("resize", () => hideHoverPreview());
      window.addEventListener("blur", () => hideHoverPreview());
      document.addEventListener("dragstart", () => hideHoverPreview());
    }

