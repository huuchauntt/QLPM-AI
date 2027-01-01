    async function handleSendFileSelected(input) {
      const file = input.files && input.files[0];
      input.value = "";
      if (!file) return;
      const targets = getTargetStations();
      const scope = commandScopeText();
      if (liveMode && !forceDemoPreview) {
        const tq = targetQueryParam(targets);
        if (!tq || !targets.length) {
          const msg = `Không gửi được tệp "${file.name}": không còn máy đích nào đang kết nối trong phạm vi hiện tại.`;
          setFilesStatus(msg, "error");
          addLog("alert", msg);
          return;
        }
        setFilesStatus(`Đang gửi tệp "${file.name}" (${formatBytes(file.size)}) tới ${targets.length} máy đích (${scope}) — ${sendOpenSuffix()}…`, "", true);
        try {
          const buf = await file.arrayBuffer();
          const url = `/api/action/send-file?filename=${encodeURIComponent(file.name)}&subdir=BaiTap&open=${sendOpenMode}&${tq}`;
          const res = await postApi(url, buf);
          const msg = `Đã gửi tệp "${file.name}" (${formatBytes(file.size)}) tới ${res.sent ?? targets.length} máy (${scope}) — file vào Desktop\\BaiTap, ${sendOpenSuffix()}.`;
          setFilesStatus(msg, "ok", true);
          addLog("info", msg);
        } catch (err) {
          const msg = `Lỗi gửi tệp "${file.name}": ${err.message}`;
          setFilesStatus(msg, "error", true);
          addLog("alert", msg);
        }
      } else {
        const msg = `[Demo] Đã gửi tệp "${file.name}" (${formatBytes(file.size)}) vào Desktop\\BaiTap trên ${scope} — ${sendOpenSuffix()}.`;
        setFilesStatus(msg, "ok");
        addLog("info", msg);
      }
    }


    function aggregateCollectResult(targetIds, baseline = null) {
      const current = stations.filter(s => targetIds.includes(s.machineId));
      const changed = baseline
        ? current.filter(s => collectSummaryInfo(s).signature !== baseline.get(s.machineId))
        : current;
      const counted = changed.length ? changed : current;
      const infos = counted.map(collectSummaryInfo);
      return {
        files: infos.reduce((sum, info) => sum + info.files, 0),
        bytes: infos.reduce((sum, info) => sum + info.bytes, 0),
        dirs: [...new Set(infos.map(info => info.dir).filter(Boolean))],
        machines: targetIds.length,
        reported: changed.length,
        changed: changed.length > 0
      };
    }

    async function waitForCollectResult(targets, baseline, response, exam = false) {
      const targetIds = targets.map(s => s.machineId).filter(Boolean);
      const responseInfo = response && typeof response === "object"
        ? collectSummaryInfo({
            collected_dir: response.collected_dir || response.dir || response.path || "",
            last_collect_summary: response.last_collect_summary || response.summary || response,
            collectedFiles: Array.isArray(response.collected_files) ? response.collected_files : []
          })
        : null;
      const box = document.getElementById("collect-result");
      if (box) {
        box.className = "collect-result show";
        box.innerHTML = `<div><strong> Đang thu bài từ ${targetIds.length} máy…</strong><div>Đang chờ số tệp, dung lượng và thư mục bài đã thu. Học sinh cần đặt file trong <code>Desktop\\NopBai</code>.</div></div>`;
      }
      let result = aggregateCollectResult(targetIds, baseline);
      for (let attempt = 0; attempt < 14; attempt += 1) {
        await new Promise(resolve => setTimeout(resolve, 900));
        await pollLiveServer();
        result = aggregateCollectResult(targetIds, baseline);
        if (result.reported >= targetIds.length) break;
      }
      if (!result.changed && responseInfo && (responseInfo.files || responseInfo.dir)) {
        result = {
          files: responseInfo.files,
          bytes: responseInfo.bytes,
          dirs: responseInfo.dir ? [responseInfo.dir] : [],
          machines: targetIds.length,
          reported: targetIds.length,
          changed: true
        };
      }
      if (!result.changed) {
        result.note = "Chưa nhận được bản tóm tắt thu bài mới; số liệu trên là kết quả gần nhất máy giáo viên đang có.";
      } else if (result.reported < targetIds.length) {
        result.note = `${result.reported}/${targetIds.length} máy đã báo kết quả thu bài.`;
      }
      result.exam = !!exam;
      showCollectResult(result);
      addLog(result.files === 0 ? "alert" : "info", result.files === 0
        ? " Thu bài được 0 tệp — học sinh có thể chưa đặt file vào Desktop\\NopBai"
        : ` Thu bài xong: ${result.files} tệp · ${formatBytes(result.bytes)}${result.dirs.length ? ` · ${result.dirs.join(", ")}` : ""}`);
      return result;
    }

    // Tắt máy/Khởi động lại bắt buộc chọn máy trước (Chọn tất cả cũng
    // tính là đã chọn): chưa chọn thì nút mờ kèm lí do ở tooltip và
    // dòng gợi ý dưới hai nút, thay vì bấm rồi mới báo. Máy đã chọn
    // đều ngoại tuyến hoặc thuộc ca kiểm tra chưa thu đủ cũng mờ kèm
    // lí do; máy chủ vẫn chặn thật theo bảng quy tắc ca (mode tắt và
    // khởi động lại đều bị chặn với máy thuộc ca).
    function updatePowerButtons() {
      const buttons = document.querySelectorAll("[data-power-action]");
      if (!buttons.length) return;
      const selectedOnline = stations
        .filter(s => selectedUids.has(s.uid) && s.status !== "offline").length;
      const examScope = typeof examGuardScope === "function"
        ? examGuardScope() : { mode: "none" };
      let reason = "";
      if (selectedUids.size === 0) {
        reason = "Chọn ít nhất 1 máy trên lưới (hoặc Chọn tất cả) trước khi tắt/khởi động lại — lệnh nguồn không áp dụng mặc định cho cả phòng.";
      } else if (!selectedOnline) {
        reason = "Máy đã chọn đang ngoại tuyến nên chưa tắt/khởi động lại từ xa được. Thầy chọn máy đang trực tuyến, hoặc dùng Bật máy (WOL) cho máy đang tắt.";
      } else if (examScope.mode === "blocked") {
        reason = `Ca kiểm tra: ${examScope.reason} Tắt/khởi động lại tạm khóa với máy đã chọn thuộc ca.`;
      }
      buttons.forEach(btn => {
        const restart = btn.dataset.powerAction === "restart";
        const verb = restart ? "Khởi động lại" : "Tắt máy";
        btn.disabled = !!reason;
        btn.setAttribute("aria-disabled", reason ? "true" : "false");
        if (reason) delete btn.dataset.examGuardDisabled;
        btn.title = reason || (`${verb} từ xa ${selectedOnline} máy đã chọn sau 10 giây (có hỏi xác nhận; bài chưa lưu có thể mất).`
          + (examScope.mode === "caution"
            ? ` Ca kiểm tra: đang có ca ${examScope.label}; máy thuộc ca sẽ bị máy chủ bỏ qua.`
            : ""));
      });
      const hintText = reason
        || `Sẽ áp dụng cho ${selectedOnline} máy đã chọn; bấm nút sẽ hỏi xác nhận và nhắc bài chưa lưu có thể mất.`;
      ["power-selection-hint", "mobile-power-selection-hint"].forEach(id => {
        const hint = document.getElementById(id);
        if (hint) hint.textContent = hintText;
      });
    }

    async function applyAction(action) {
      const targets = getTargetStations();
      const scope = commandScopeText();
      const isLive = liveMode && !forceDemoPreview;
      const tq = targetQueryParam(targets);
      // Selected machines all went offline (or none online): STOP. Never
      // widen the command to the whole room. Wake-on-LAN targets offline
      // machines on purpose, so it is exempt.
      if (action !== "wol_on" && targets.length === 0) {
        addLog("alert", "Không gửi lệnh: không còn máy đích trực tuyến nào (máy đã chọn có thể vừa ngoại tuyến).");
        return;
      }
      if (isLive && action !== "wol_on" && !tq) {
        addLog("alert", "Không gửi lệnh: danh sách máy đích trống.");
        return;
      }
      // Destructive / hard-to-undo actions ask first, naming the exact
      // scope so a stray click cannot wipe work on the whole room.
      if ((action === "power_off" || action === "power_restart")
          && selectedUids.size > 0) {
        const restart = action === "power_restart";
        if (!(await showConfirmModal({
          title: restart ? "Khởi động lại máy từ xa" : "Tắt máy từ xa",
          message: `${restart ? "Khởi động lại" : "Tắt máy"} từ xa ${scope} sau 10 giây?\n\nBài làm chưa lưu trên các máy này có thể bị mất. Thầy chắc chắn muốn ${restart ? "khởi động lại" : "tắt"} không?`,
          confirmText: restart ? "Khởi động lại" : "Tắt máy",
          danger: true,
        }))) {
          return;
        }
      }
      if (action === "clear_desktop"
          && !(await showConfirmModal({
            title: "Dọn Desktop học sinh",
            message: `Clear Desktop trên ${scope}?\n\nTệp trên Desktop học sinh sẽ được dọn vào thư mục lưu tạm (shortcut dạy học và thư mục ThiThucHanh_ của bài thi thực hành được giữ nguyên, kể cả khi ca đã kết thúc mà bài chưa thu đủ). Thầy chắc chắn muốn dọn không?`,
            confirmText: "Dọn Desktop",
          }))) {
        return;
      }
      if (action === "collect" && examCollect
          && !(await showConfirmModal({
            title: "Thu bài chế độ kiểm tra",
            message: `Thu bài KIỂM TRA từ ${scope}?\n\nBài đã lưu và kiểm chứng trên máy giáo viên sẽ TỰ XÓA khỏi Desktop\\NopBai trên máy học sinh. Thầy chắc chắn muốn thu không?`,
            confirmText: "Thu & xóa trên HS",
            danger: true,
          }))) {
        return;
      }

      if (action === "lock") {
        if (isLive) {
          try {
            const res = await postApi(`/api/action/lock?${tq}`);
            addLog("alert", ` Đã gửi lệnh KHÓA máy tới ${res.sent} máy`);
          } catch (err) {
            addLog("alert", `Lỗi khóa máy: ${err.message}`);
          }
        } else {
          targets.forEach(s => { s.locked = true; s.blank = false; });
          addLog("alert", `[Demo] Đã khóa chuột & phím trên ${scope}`);
        }
      } else if (action === "unlock") {
        if (isLive) {
          try {
            const res = await postApi(`/api/action/unlock?${tq}`);
            addLog("info", ` Đã gửi lệnh MỞ KHÓA tới ${res.sent} máy`);
          } catch (err) {
            addLog("alert", `Lỗi mở khóa: ${err.message}`);
          }
        } else {
          targets.forEach(s => { s.locked = false; s.blank = false; s.mode = "normal"; });
          addLog("info", `[Demo] Đã mở khóa toàn bộ ${scope}`);
        }
      } else if (action === "blank") {
        const turningOn = targets.some(s => !s.blank);
        if (isLive) {
          try {
            const path = turningOn
              ? `/api/action/lock?message=${encodeURIComponent("Màn hình đang che — Chú ý nghe giảng")}&${tq}`
              : `/api/action/unlock?${tq}`;
            const res = await postApi(path);
            targets.forEach(s => { s.blank = turningOn; });
            addLog("info", ` Đã ${turningOn ? "che" : "bỏ che"} màn hình trên ${res.sent} máy`);
          } catch (err) {
            addLog("alert", `Lỗi che màn hình: ${err.message}`);
          }
        } else {
          targets.forEach(s => { s.blank = turningOn; });
          addLog("info", `[Demo] Đã ${turningOn ? "che" : "bỏ che"} màn hình trên ${scope}`);
        }
      } else if (action === "collect") {
        if (isLive) {
          const baseline = new Map(targets.map(s => [s.machineId, collectSummaryInfo(s).signature]));
          try {
            const res = await postApi(`/api/action/collect?source_dir=NopBai${examCollect ? "&exam=1" : ""}&${tq}`);
            addLog("info", `Đã phát lệnh Thu bài từ Desktop\\NopBai tới ${res.sent ?? targets.length} máy (${scope})${examCollect ? " — chế độ kiểm tra: lưu và kiểm chứng xong tự xóa bài trên máy học sinh" : ""} — đang chờ kết quả`);
            await waitForCollectResult(targets, baseline, res, examCollect);
          } catch (err) {
            addLog("alert", `Lỗi thu bài: ${err.message}`);
          }
        } else {
          targets.forEach(s => {
            ensureStationSignals(s);
            s.submitted = true;
            s.collected_dir = "Demo\\BaiDaThu";
            s.last_collect_summary = { file_count: 1, total_bytes: 1024 };
          });
          showCollectResult({ files: targets.length, bytes: targets.length * 1024, dirs: ["Demo\\BaiDaThu"], machines: targets.length, exam: examCollect });
          addLog("info", `[Demo] Đã thu bài từ Desktop\\NopBai trên ${scope}${examCollect ? " — chế độ kiểm tra: thu xong tự xóa bài trên máy học sinh (mô phỏng)" : ""}`);
        }
      } else if (action === "send_file") {
        const picker = document.getElementById("send-file-input");
        if (picker) picker.click();
        return;
      } else if (action === "clear_desktop") {
        if (isLive) {
          try {
            const res = await postApi(`/api/action/clear-desktop?${tq}`);
            addLog("info", ` Đã gửi lệnh Clear Desktop an toàn tới ${res.sent} máy`);
          } catch (err) {
            addLog("alert", `Lỗi Clear Desktop: ${err.message}`);
          }
        } else {
          addLog("info", `[Demo] Đã Clear Desktop an toàn trên ${scope} (giữ nguyên shortcut dạy học và thư mục ThiThucHanh_, chuyển tệp rác vào lưu tạm có dấu thời gian)`);
        }
      } else if (action === "wol_on") {
        const offStations = stations.filter(s => s.status === "offline");
        if (isLive) {
          const macs = (selectedUids.size > 0
            ? stations.filter(s => selectedUids.has(s.uid))
            : offStations
          ).map(s => s.mac).filter(m => m && m !== "00:00:00:00:00:00");
          if (macs.length === 0) {
            addLog("info", "Chưa có địa chỉ MAC của máy ngoại tuyến để gửi Wake-on-LAN");
          } else {
            try {
              const res = await postApi(`/api/action/wol?macs=${encodeURIComponent(macs.join(","))}`);
              addLog("info", ` Đã phát gói Wake-on-LAN (102 byte) bật ${res.sent} máy từ xa!`);
            } catch (err) {
              addLog("alert", `Lỗi Wake-on-LAN: ${err.message}`);
            }
          }
        } else {
          const demoOff = selectedUids.size > 0 && !selectAllExplicit
            ? offStations.filter(s => selectedUids.has(s.uid)) : offStations;
          if (demoOff.length === 0) {
            addLog("info", "[Demo] Máy đã chọn đang bật hoặc không có máy ngoại tuyến cần Wake-on-LAN");
          } else {
            demoOff.forEach(s => {
              s.status = "online";
              s.appType = "word";
              s.appName = "Vừa bật (WOL)";
              s.app = "Windows Desktop — Đã kết nối LAN tự động";
              s.student = s.student === "(Chưa đăng nhập)" ? "Sẵn sàng đăng nhập" : s.student;
              s.cpu = 11; s.ram = 32;
            });
            addLog("info", ` [Demo] Đã mô phỏng Wake-on-LAN (Magic Packet 102 byte) bật ${demoOff.length} máy mẫu; không gửi gói thật.`);
          }
        }
      } else if (action === "power_off" || action === "power_restart") {
        const restart = action === "power_restart";
        const verb = restart ? "Khởi động lại" : "Tắt máy";
        if (selectedUids.size === 0) {
          // Nút đã mờ kèm lí do khi chưa chọn; đường này chỉ còn khi
          // gọi từ menu chuột phải/phím tắt sau khi lựa chọn vừa mất.
          addLog("alert", `An toàn: Hãy tích chọn ít nhất 1 máy (hoặc bấm Chọn tất cả) trước khi gửi lệnh ${verb} từ xa!`);
        } else if (isLive) {
          try {
            const res = await postApi(
              `/api/action/power?mode=${restart ? "restart" : "shutdown"}&delay=10&${tq}`);
            selectedUids.clear();
            selectAllExplicit = false;
            addLog("alert", ` Đã gửi lệnh ${verb} từ xa (10 giây) tới ${res.sent} máy`);
            if (Number(res.skipped_exam || 0) > 0 && res.message) {
              addLog("alert", ` ${res.message}`);
            }
          } catch (err) {
            addLog("alert", `Lỗi ${verb.toLowerCase()} từ xa: ${err.message}`);
          }
        } else {
          targets.forEach(s => {
            s.status = "offline";
            s.locked = false; s.blank = false; s.hand = false; s.alert = false;
            s.appName = restart ? "Đang khởi động lại" : "Ngoại tuyến";
            s.cpu = 0; s.ram = 0;
          });
          const restartTargets = restart ? [...targets] : [];
          selectedUids.clear();
          selectAllExplicit = false;
          addLog("alert", ` [Demo] Đã mô phỏng ${verb} từ xa tới ${scope}${restart ? "; máy mẫu tự trực tuyến lại sau khoảng 3 giây" : "; máy mẫu giữ ngoại tuyến tới khi khôi phục phòng mẫu/WOL"}`);
          if (restart) setTimeout(() => {
            if (liveMode && !forceDemoPreview) return;
            restartTargets.forEach(s => {
              if (!stations.includes(s) || s.status !== "offline") return;
              s.status = "online"; s.appType = "word"; s.appName = "Word";
              s.app = "Bài thực hành mẫu (vừa khởi động lại)"; s.cpu = 14; s.ram = 38;
            });
            renderGrid();
            addLog("info", `[Demo] Máy mẫu đã khởi động lại và trực tuyến lại: ${scope}`);
          }, 3000);
        }
      } else if (action === "checkin") {
        if (isLive) {
          try {
            const prompt = encodeURIComponent("Nhập Họ và tên + Lớp để điểm danh đầu tiết:");
            const res = await postApi(`/api/action/checkin?prompt=${prompt}&${tq}`);
            // Cả lớp: máy đang thi lý thuyết bị server bỏ qua (không
            // mở điểm danh giữa giờ) — không đánh dấu chờ lên chúng
            // và báo rõ số máy bỏ qua.
            const skippedIds = new Set(Array.isArray(res.skipped_machine_ids) ? res.skipped_machine_ids : []);
            targets.forEach(s => {
              ensureStationSignals(s);
              if (!skippedIds.has(s.machineId)) s.checkin_pending = true;
            });
            addLog("info", ` Đã gửi điểm danh tới ${res.sent ?? targets.length} máy (${scope}) — máy đang chờ sẽ hiện badge Chờ điểm danh`);
          } catch (err) {
            addLog("alert", `Lỗi gửi điểm danh: ${err.message}`);
          }
        } else {
          targets.forEach(s => { ensureStationSignals(s); s.checkin_pending = true; });
          addLog("info", ` [Demo] Đã bật điểm danh trên ${scope}`);
        }
      } else if (action === "checkin_cancel") {
        if (isLive) {
          try {
            const res = await postApi(`/api/action/checkin-cancel?${tq}`);
            targets.forEach(s => { ensureStationSignals(s); s.checkin_pending = false; });
            addLog("info", ` Đã hủy điểm danh trên ${res.sent ?? targets.length} máy (${scope})`);
          } catch (err) {
            addLog("alert", `Lỗi hủy điểm danh: ${err.message}`);
          }
        } else {
          targets.forEach(s => { ensureStationSignals(s); s.checkin_pending = false; });
          addLog("info", ` [Demo] Đã hủy điểm danh trên ${scope}`);
        }
      }
      renderGrid();
    }

    async function closeAllAppsFleet() {
      // Respect the current selection like every other command: a
      // subset selection closes apps only there; no selection (or
      // explicit select-all) means the whole room. Selected machines
      // that all went offline stop the command instead of widening it.
      const targets = getTargetStations();
      const scope = commandScopeText();
      if (targets.length === 0) {
        addLog("alert", "Không gửi lệnh Tắt hết App: không còn máy đích trực tuyến nào (máy đã chọn có thể vừa ngoại tuyến).");
        return;
      }
      if (!(await showConfirmModal({
        title: "Tắt hết ứng dụng học sinh",
        message: `Tắt hết ứng dụng học sinh đang mở trên ${scope}?\n\nBài làm chưa lưu trong các ứng dụng đó có thể bị mất (Windows & MayTram được giữ nguyên). Thầy chắc chắn muốn tắt không?`,
        confirmText: "Tắt hết App",
        danger: true,
      }))) {
        return;
      }
      if (liveMode && !forceDemoPreview) {
        const tq = targetQueryParam(targets);
        if (!tq) {
          addLog("alert", "Không gửi lệnh Tắt hết App: danh sách máy đích trống.");
          return;
        }
        try {
          const res = await postApi(`/api/action/close-all?${tq}`);
          addLog("alert", ` Đã gửi lệnh TẮT HẾT ứng dụng học sinh tới ${res.sent ?? targets.length} máy (${scope}, giữ nguyên Windows & MayTram)`);
        } catch (err) {
          addLog("alert", `Lỗi tắt hết ứng dụng: ${err.message}`);
        }
        return;
      }
      let closedTotal = 0;
      targets.forEach(s => {
        closedTotal += s.runningApps.length;
        s.runningApps = ["MayTram.exe (Bảo vệ)", "explorer.exe (Windows)"];
        s.appType = "clean_desktop";
        s.appName = "Desktop sạch";
        s.app = "Đã tắt hết ứng dụng — Sẵn sàng học";
        s.mode = "normal";
        if (s.alert) { s.alert = false; s.status = "online"; }
      });
      addLog("alert", ` [Demo] Đã TẮT HẾT toàn bộ ứng dụng đang chạy (${closedTotal} tiến trình HS) trên ${scope} (giữ nguyên Windows & MayTram)`);
      renderGrid();
    }

    function openLaunchFleetModal() {
      closeAllPopups();
      const scope = commandScopeText();
      const hasSubset = selectedUids.size > 0 && !selectAllExplicit;
      const titleEl = document.getElementById("launch-fleet-title");
      const subEl = document.getElementById("launch-fleet-sub");
      const customBtn = document.getElementById("launch-custom-btn");
      if (titleEl) titleEl.innerHTML = `${icon("apps")} ${!liveMode || forceDemoPreview ? "[Demo] " : ""}Mở 1 Ứng dụng — ${escapeHtml(scope)}`;
      if (subEl) subEl.textContent = !liveMode || forceDemoPreview ? `Demo · dữ liệu giả: chỉ mô phỏng mở ứng dụng trên ${scope}` : `Phát lệnh mở tới ${scope}`;
      if (customBtn) customBtn.textContent = hasSubset ? "Phát máy chọn" : "Phát cả phòng";
      document.getElementById("launch-fleet-modal").classList.remove("hidden");
    }

    function closeLaunchFleetModal() {
      document.getElementById("launch-fleet-modal").classList.add("hidden");
    }

    async function launchOneAppFleet(key, label, previewType, exeName) {
      const targets = getTargetStations();
      const scope = commandScopeText();
      const tq = targetQueryParam(targets);
      if (targets.length === 0 || (liveMode && !forceDemoPreview && !tq)) {
        addLog("alert", "Không gửi lệnh: các máy đang chọn đều ngoại tuyến hoặc chưa có máy trực tuyến nào.");
        return;
      }
      const maximize = !!document.getElementById("launch-maximize")?.checked;
      const maxFlag = maximize ? " (Maximize)" : "";
      closeLaunchFleetModal();

      if (liveMode && !forceDemoPreview) {
        try {
          const res = await postApi(`/api/action/launch-all?program=${encodeURIComponent(exeName)}&maximize=${maximize}&${tq}`);
          addLog("info", ` Đã phát lệnh mở "${label}" (${exeName})${maxFlag} tới ${res.sent} máy (${scope})`);
        } catch (err) {
          addLog("alert", `Lỗi mở ứng dụng "${label}": ${err.message}`);
        }
        return;
      }

      targets.forEach(s => {
        s.appType = previewType;
        s.appName = label;
        s.app = `${label} — Mở đồng loạt bởi GV`;
        s.runningApps = [`${exeName} (Đang chạy)`, "MayTram.exe (Bảo vệ)"];
        s.locked = false;
        s.blank = false;
        s.mode = "normal";
        if (s.alert) { s.alert = false; s.status = "online"; }
      });
      addLog("info", ` [Demo] Đã mở "${label}" (${exeName})${maxFlag} trên ${targets.length} máy (${scope})`);
      renderGrid();
    }

    function launchCustomAppFleet() {
      const val = (document.getElementById("custom-app-input")?.value || "").trim();
      if (!val) {
        addLog("alert", "Hãy nhập tên phần mềm, đường dẫn .EXE hoặc địa chỉ bài học trước khi bấm phát.");
        const inp = document.getElementById("custom-app-input");
        if (inp) inp.focus();
        return;
      }
      launchOneAppFleet("custom", val.slice(0, 22), inferAppType(val), val);
      document.getElementById("custom-app-input").value = "";
    }

    // === USB storage lock (real per-station state from /api/stations) ===
    function updateUsbStatus() {
      const lockBtn = document.getElementById("btn-usb-lock");
      const unlockBtn = document.getElementById("btn-usb-unlock");
      if (!lockBtn && !unlockBtn && !document.getElementById("lock-status-board")) return;
      const targets = getTargetStations();
      const scopeLabel = selectedUids.size > 0 && !selectAllExplicit ? "máy đã chọn" : "cả phòng";
      targets.forEach(ensureStationSignals);
      const reported = targets.filter(st => st.usb_locked !== null && st.usb_locked !== undefined);
      const lockedCount = reported.filter(st => st.usb_locked === true).length;
      const errors = targets.filter(st => st.usb_lock_error);
      let text;
      if (!targets.length) text = "USB: chưa có máy trực tuyến trong phạm vi hiện tại";
      else if (errors.length) {
        text = `USB: lỗi ở ${errors.length}/${targets.length} máy (${scopeLabel}) — ` +
          errors.slice(0, 3).map(st => `${stationNumberLabel(st)}: ${st.usb_lock_error}`).join("; ") +
          (errors.length > 3 ? `; và ${errors.length - 3} máy nữa` : "");
      } else if (reported.length === targets.length && lockedCount === targets.length) {
        text = `USB: đang khóa tất cả (${lockedCount}/${targets.length} ${scopeLabel})`;
      } else if (reported.length === targets.length && lockedCount === 0) {
        text = `USB: đang mở tất cả (0/${targets.length} ${scopeLabel} bị khóa)`;
      } else if (reported.length > 0) {
        text = `USB: khóa ở ${lockedCount}/${reported.length} máy đã báo (${scopeLabel})`;
      } else {
        text = `USB: chưa rõ trạng thái (${scopeLabel}) — máy học sinh chưa báo về`;
      }
      // Số máy hiện ở bảng trạng thái khóa; chi tiết lỗi từng máy
      // nằm ở tooltip ô USB của bảng, không thêm dòng trùng.
      const boardUsb = document.getElementById("lock-board-usb");
      if (boardUsb) boardUsb.title = text;
      if (lockBtn) {
        lockBtn.disabled = usbBusy || !targets.length;
        lockBtn.setAttribute("aria-pressed",
          reported.length && lockedCount === reported.length ? "true" : "false");
      }
      if (unlockBtn) {
        unlockBtn.disabled = usbBusy || !targets.length;
        unlockBtn.setAttribute("aria-pressed",
          reported.length && lockedCount === 0 ? "true" : "false");
      }
      if (typeof renderLockStatusBoard === "function") renderLockStatusBoard();
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
    }

    async function setUsbLock(locked) {
      if (usbBusy) return;
      const targets = getTargetStations();
      const scope = commandScopeText();
      const verb = locked ? "Khóa" : "Mở";
      if (!targets.length) {
        addLog("alert", `Không ${verb.toLowerCase()} được USB: không có máy trực tuyến nào trong phạm vi hiện tại.`);
        return;
      }
      if (locked && !(await showConfirmModal({
        title: "Khóa cổng USB lưu trữ",
        message: `Khóa cổng USB lưu trữ trên ${scope}?\n\nHọc sinh sẽ không đọc/ghi được USB lưu trữ trên các máy này cho đến khi thầy mở khóa. Thầy chắc chắn muốn khóa không?`,
        confirmText: "Khóa USB",
        danger: true,
      }))) {
        return;
      }
      if (!liveMode || forceDemoPreview) {
        targets.forEach(st => { ensureStationSignals(st); st.usb_locked = !!locked; st.usb_lock_error = ""; });
        addLog(locked ? "alert" : "info", `[Demo] Đã ${verb.toLowerCase()} cổng USB lưu trữ trên ${scope}`);
        renderGrid();
        return;
      }
      const tq = targetQueryParam(targets);
      if (!tq) {
        addLog("alert", `Không ${verb.toLowerCase()} được USB: danh sách máy đích trống.`);
        return;
      }
      usbBusy = true;
      updateUsbStatus();
      try {
        const res = await postApi(`/api/action/usb-lock?locked=${locked ? "true" : "false"}&${tq}`);
        addLog(locked ? "alert" : "info",
          `Đã gửi lệnh ${verb} USB tới ${res.sent ?? targets.length} máy (${scope}) — trạng thái từng máy hiện ở menu Khóa và trên thẻ máy`);
        await new Promise(resolve => setTimeout(resolve, 700));
        await pollLiveServer();
        const targetIds = new Set(targets.map(st => st.machineId));
        const errors = stations.filter(st => targetIds.has(st.machineId) && st.usb_lock_error);
        if (errors.length) {
          addLog("alert", `${verb} USB chưa đạt ở ${errors.length} máy: ` +
            errors.slice(0, 4).map(st => `${stationNumberLabel(st)} (${st.usb_lock_error})`).join("; "));
        }
      } catch (err) {
        addLog("alert", `Lỗi ${verb.toLowerCase()} USB (${scope}): ${err.message}`);
      } finally {
        usbBusy = false;
        updateUsbStatus();
      }
    }

    // === Send / collect folders, send-file list, exam collect ===
    let lastPathsErrorKey = "";
    const DEMO_SEND_DIR = "Demo\\BaiTapGui (dữ liệu giả)";
    const DEMO_COLLECT_DIR = "Demo\\BaiDaThu (dữ liệu giả)";
    const DEMO_SEND_FILES = [
      { name: "BaiThucHanh_Tin7.docx", size: 24576 },
      { name: "BangDiem_Mau.xlsx", size: 18432 },
      { name: "ThuatToan_Scratch.sb3", size: 98304 },
      { name: "HuongDan_BaiTap.pdf", size: 512000 },
    ];

    function setFilesStatus(text, kind = "", scroll = false) {
      const el = document.getElementById("files-status");
      if (!el) return;
      el.textContent = text || "";
      el.className = `files-note${kind ? ` ${kind}` : ""}`;
      // The panel is taller than small teacher screens: bring send
      // progress/results into view instead of leaving them below the fold.
      if (scroll && text && el.offsetParent) {
        try { el.scrollIntoView({ block: "nearest" }); } catch (e) {}
      }
    }

    function applyFilePaths(data) {
      if (!data || typeof data !== "object") return;
      if (typeof data.send_dir === "string") filePaths.send_dir = data.send_dir;
      if (typeof data.collect_dir === "string") filePaths.collect_dir = data.collect_dir;
      if (typeof data.path === "string" && data.path) {
        // pick-folder also returns the chosen path directly.
        if (!filePaths.send_dir && !filePaths.collect_dir) filePaths.send_dir = data.path;
      }
    }

    function renderSendFileList() {
      const box = document.getElementById("send-file-list");
      if (!box) return;
      const live = liveMode && !forceDemoPreview;
      const visibleFiles = live ? sendFiles : DEMO_SEND_FILES;
      const key = JSON.stringify([sendFilesState, sendFilesError, live, pathsBusy, sendOpenMode,
        visibleFiles.map(f => [f.name, f.size])]);
      if (key === sendFilesRenderKey) return;
      sendFilesRenderKey = key;
      if (!live) {
        box.innerHTML = `<div class="files-note">Demo · dữ liệu giả: danh sách file mẫu trong <code>${escapeHtml(DEMO_SEND_DIR)}</code>; không đọc thư mục/file thật.</div>` +
          visibleFiles.map(f => `
        <div class="send-file-row">
          <span class="send-file-name" title="${escapeHtml(f.name)}">${icon("file", "ic-sm")} ${escapeHtml(f.name)}</span>
          <span class="send-file-size">${escapeHtml(formatBytes(f.size))}</span>
          <button data-keep-open="1" data-action="send-from-folder" data-filename="${escapeHtml(f.name)}"
            class="files-btn" title="[Demo] Mô phỏng gửi file mẫu ${escapeHtml(f.name)} tới ${escapeHtml(commandScopeText())}">${icon("upload", "ic-sm")}Gửi</button>
        </div>`).join("");
        return;
      }
      if (sendFilesState === "loading") {
        box.innerHTML = `<div class="files-note">Đang đọc thư mục gửi…</div>`;
        return;
      }
      if (sendFilesState === "error") {
        box.innerHTML = `<div class="files-note error">Chưa đọc được thư mục gửi: ${escapeHtml(sendFilesError)} Chọn lại thư mục rồi bấm Làm mới.</div>`;
        return;
      }
      if (!filePaths.send_dir) {
        box.innerHTML = `<div class="files-note">Chưa chọn thư mục gửi — bấm Chọn… ở trên.</div>`;
        return;
      }
      if (!sendFiles.length) {
        box.innerHTML = `<div class="files-note">Thư mục gửi chưa có file. Chép file bài vào <code>${escapeHtml(filePaths.send_dir)}</code> rồi bấm Làm mới — file trong thư mục con thì bấm <strong>Gửi cả thư mục</strong>.</div>`;
        return;
      }
      box.innerHTML = sendFiles.map(f => `
        <div class="send-file-row">
          <span class="send-file-name" title="${escapeHtml(f.name)}">${icon("file", "ic-sm")} ${escapeHtml(f.name)}</span>
          <span class="send-file-size">${escapeHtml(formatBytes(f.size))}</span>
          <button data-exam-guard="1" data-keep-open="1" data-action="send-from-folder" data-filename="${escapeHtml(f.name)}"
            ${pathsBusy ? "disabled" : ""}
            class="files-btn" title="Gửi file ${escapeHtml(f.name)} từ thư mục gửi vào Desktop\\BaiTap trên máy đã chọn (chưa chọn: cả phòng) — ${escapeHtml(sendOpenSuffix())}">${icon("upload", "ic-sm")}Gửi</button>
        </div>`).join("");
    }

    function updateFilesPanel() {
      const live = liveMode && !forceDemoPreview;
      syncSendOpenUI();
      const scope = document.getElementById("files-scope");
      if (scope) scope.textContent = `${live ? "" : "Demo · dữ liệu giả · "}Phạm vi: ${commandScopeText()} · ${sendOpenLabel()}`;
      const sendFolderBtn = document.getElementById("btn-send-folder");
      if (sendFolderBtn) {
        sendFolderBtn.disabled = pathsBusy;
        sendFolderBtn.title = !live
          ? "[Demo] Mô phỏng gửi cả thư mục mẫu tới máy mẫu; không đọc/gửi thư mục thật"
          : `Gửi toàn bộ thư mục gửi${filePaths.send_dir ? ` "${filePaths.send_dir}"` : " đã chọn"} (kể cả thư mục con, giữ nguyên cấu trúc) vào Desktop\\BaiTap trên máy đã chọn (chưa chọn: cả phòng) — ${sendOpenSuffix()}`;
      }
      const pickerBtn = document.getElementById("btn-send-file-picker");
      if (pickerBtn) {
        pickerBtn.disabled = pathsBusy;
        pickerBtn.title = `Chọn một file bất kỳ trên máy giáo viên để gửi vào Desktop\\BaiTap trên máy đã chọn (chưa chọn: cả phòng) — ${sendOpenSuffix()}`;
      }
      const sendInput = document.getElementById("send-dir-input");
      const collectInput = document.getElementById("collect-dir-input");
      // Demo không hiện đường dẫn thật đã nhớ; quay Live sẽ nạp lại.
      if (sendInput && document.activeElement !== sendInput) sendInput.value = live ? (filePaths.send_dir || "") : DEMO_SEND_DIR;
      if (collectInput && document.activeElement !== collectInput) collectInput.value = live ? (filePaths.collect_dir || "") : DEMO_COLLECT_DIR;
      const pathBtnTitles = {
        "btn-pick-send-dir": "Mở hộp thoại chọn thư mục gửi bài trên máy giáo viên và lưu lại",
        "btn-pick-collect-dir": "Mở hộp thoại chọn thư mục lưu bài đã thu trên máy giáo viên và lưu lại",
        "btn-save-paths": "Lưu hai đường dẫn thư mục gửi và thư mục lưu bài đã thu như đang ghi ở trên",
        "btn-refresh-send-files": "Đọc lại danh sách file trong thư mục gửi đã chọn"
      };
      Object.entries(pathBtnTitles).forEach(([id, title]) => {
        const btn = document.getElementById(id);
        if (!btn) return;
        const pick = id.startsWith("btn-pick-");
        btn.disabled = pathsBusy || (!live && pick);
        btn.title = live ? title
          : pick ? "Demo · dữ liệu giả: không mở hộp thoại chọn thư mục thật; đường dẫn mẫu chỉ để xem giao diện"
          : `[Demo] ${title} (chỉ mô phỏng trên dữ liệu mẫu)`;
      });
      const row = document.getElementById("exam-collect-row");
      const toggle = document.getElementById("exam-collect-toggle");
      const status = document.getElementById("exam-collect-status");
      const label = document.getElementById("btn-collect-label");
      const pill = document.getElementById("exam-pill");
      if (row) row.classList.toggle("on", examCollect);
      if (toggle && toggle.checked !== examCollect) toggle.checked = examCollect;
      const demoFiles = !liveMode || forceDemoPreview;
      if (status) status.textContent = examCollect
        ? `${demoFiles ? "[Demo] " : ""}Đang BẬT — thu xong tự xóa bài trên máy HS${demoFiles ? " (mô phỏng)" : ""}.`
        : "Đang tắt — bài vẫn còn trên máy HS.";
      if (label) label.textContent = examCollect ? "Thu bài kiểm tra (tự xóa sau thu)" : "Thu bài";
      if (pill) {
        pill.className = examCollect ? "" : "exam-off";
        pill.textContent = demoFiles ? "DEMO · KIỂM TRA: thu xong tự xóa (mô phỏng)" : "KIỂM TRA: thu xong tự xóa";
      }
      renderSendFileList();
      if (typeof applyExamGuardUI === "function") applyExamGuardUI();
    }

    async function loadFilePaths() {
      if (!liveMode || forceDemoPreview) { updateFilesPanel(); return; }
      try {
        const data = await fetchJsonWithTimeout(`${API_BASE}/api/settings/paths`, 4000);
        applyFilePaths(data);
        lastPathsErrorKey = "";
        updateFilesPanel();
        await loadSendFiles(false);
      } catch (err) {
        const msg = `Chưa tải được thư mục gửi/lưu đã nhớ: ${err.message}. Thầy vẫn chọn thư mục bằng nút Chọn thư mục được.`;
        setFilesStatus(msg, "error");
        if (lastPathsErrorKey !== msg) {
          lastPathsErrorKey = msg;
          addLog("alert", msg);
        }
        updateFilesPanel();
      }
    }

    async function loadSendFiles(manual = false) {
      if (!liveMode || forceDemoPreview) {
        sendFilesState = "demo";
        updateFilesPanel();
        if (manual) setFilesStatus(`[Demo] Thư mục gửi mẫu có ${DEMO_SEND_FILES.length} file giả; không đọc thư mục thật.`, "ok");
        return;
      }
      sendFilesState = "loading";
      renderSendFileList();
      try {
        const data = await fetchJsonWithTimeout(`${API_BASE}/api/send-files`, 6000);
        if (typeof data.send_dir === "string" && data.send_dir) filePaths.send_dir = data.send_dir;
        sendFiles = (Array.isArray(data.files) ? data.files : [])
          .filter(f => f && typeof f.name === "string" && f.name)
          .map(f => ({ name: f.name, size: Number(f.size || 0) || 0 }));
        sendFilesState = "ok";
        sendFilesError = "";
        if (manual) {
          setFilesStatus(sendFiles.length
            ? `Thư mục gửi có ${sendFiles.length} file. Bấm Gửi ở từng file, hoặc Gửi cả thư mục để phát toàn bộ.`
            : "Thư mục gửi chưa có file ở cấp ngoài cùng (file trong thư mục con vẫn gửi được bằng Gửi cả thư mục).", "ok");
        }
      } catch (err) {
        sendFilesState = "error";
        sendFilesError = err.message;
        sendFiles = [];
        if (manual) addLog("alert", `Chưa đọc được danh sách file trong thư mục gửi: ${err.message}`);
      }
      updateFilesPanel();
    }

    async function saveFilePaths() {
      if (!liveMode || forceDemoPreview) {
        const msg = `[Demo] Đã mô phỏng lưu đường dẫn mẫu: gửi ${DEMO_SEND_DIR} · thu ${DEMO_COLLECT_DIR}; không ghi cấu hình thật.`;
        setFilesStatus(msg, "ok"); addLog("info", msg); updateFilesPanel();
        return;
      }
      const sendDir = (document.getElementById("send-dir-input")?.value || "").trim();
      const collectDir = (document.getElementById("collect-dir-input")?.value || "").trim();
      if (!sendDir && !collectDir) {
        setFilesStatus("Hai đường dẫn đang trống — hãy chọn thư mục hoặc ghi đường dẫn rồi bấm Lưu đường dẫn.", "error");
        return;
      }
      pathsBusy = true;
      updateFilesPanel();
      try {
        const res = await postApi(
          `/api/settings/paths?send_dir=${encodeURIComponent(sendDir)}&collect_dir=${encodeURIComponent(collectDir)}`);
        applyFilePaths(res);
        if (!res.send_dir && !res.collect_dir) filePaths = { send_dir: sendDir, collect_dir: collectDir };
        setFilesStatus(`Đã nhớ thư mục gửi: ${filePaths.send_dir || "(chưa chọn)"} · Thư mục lưu bài đã thu: ${filePaths.collect_dir || "(chưa chọn)"}`, "ok");
        addLog("info", `Đã lưu thư mục gửi "${filePaths.send_dir || "(chưa chọn)"}" và thư mục lưu bài đã thu "${filePaths.collect_dir || "(chưa chọn)"}"`);
        await loadSendFiles(false);
      } catch (err) {
        setFilesStatus(`Chưa lưu được đường dẫn: ${err.message}`, "error");
        addLog("alert", `Chưa lưu được thư mục gửi/lưu bài: ${err.message}`);
      } finally {
        pathsBusy = false;
        updateFilesPanel();
      }
    }

    async function pickFolder(kind) {
      const label = kind === "collect" ? "thư mục lưu bài đã thu" : "thư mục gửi bài";
      if (!liveMode || forceDemoPreview) {
        const msg = `[Demo] Không mở hộp thoại chọn ${label} thật; panel đang hiện đường dẫn mẫu để xem giao diện.`;
        setFilesStatus(msg, "error"); addLog("alert", msg);
        return;
      }
      if (pathsBusy) return;
      pathsBusy = true;
      setFilesStatus(`Đang mở hộp thoại chọn ${label} trên máy giáo viên…`);
      updateFilesPanel();
      try {
        // Not postApi(): cancelling the native dialog returns ok=false,
        // which is a normal choice, not an error.
        const res = await fetch(`${API_BASE}/api/action/pick-folder?kind=${encodeURIComponent(kind)}`, {
          method: "POST", cache: "no-store", headers: authHeaders()
        });
        let data = {};
        try { data = await res.json(); } catch (e) { data = { ok: false, error: `HTTP ${res.status}` }; }
        const errText = String(data.error || "");
        const cancelled = data.ok === false &&
          (!errText || /cancel|hủy|huy/i.test(errText) || data.cancelled === true);
        if (cancelled) {
          setFilesStatus(`Đã hủy chọn ${label}; giữ nguyên đường dẫn cũ.`);
          return;
        }
        if (!res.ok || data.ok === false) throw new Error(errText || `HTTP ${res.status}`);
        applyFilePaths(data);
        if (typeof data.path === "string" && data.path) {
          if (kind === "collect") filePaths.collect_dir = data.path;
          else filePaths.send_dir = data.path;
        }
        const chosen = kind === "collect" ? filePaths.collect_dir : filePaths.send_dir;
        setFilesStatus(`Đã chọn và nhớ ${label}: ${chosen}`, "ok");
        addLog("info", `Đã chọn ${label}: ${chosen}`);
        if (kind === "send") await loadSendFiles(false);
      } catch (err) {
        setFilesStatus(`Chưa chọn được ${label}: ${err.message}`, "error");
        addLog("alert", `Chưa chọn được ${label}: ${err.message}`);
      } finally {
        pathsBusy = false;
        updateFilesPanel();
      }
    }

    async function sendFromFolder(filename) {
      const name = String(filename || "").trim();
      if (!name || pathsBusy) return;
      const targets = getTargetStations();
      const scope = commandScopeText();
      if (!targets.length) {
        const msg = `Không gửi được file "${name}": không có máy nào đang kết nối trong phạm vi hiện tại.`;
        setFilesStatus(msg, "error");
        addLog("alert", msg);
        return;
      }
      if (!liveMode || forceDemoPreview) {
        const msg = `[Demo] Đã mô phỏng gửi file mẫu "${name}" tới ${targets.length} máy mẫu (${scope}) — vào Desktop\\BaiTap, ${sendOpenSuffix()}; không gửi file thật.`;
        setFilesStatus(msg, "ok", true); addLog("info", msg);
        return;
      }
      const tq = targetQueryParam(targets);
      if (!tq) {
        const msg = `Không gửi được file "${name}": danh sách máy đích trống.`;
        setFilesStatus(msg, "error");
        addLog("alert", msg);
        return;
      }
      pathsBusy = true;
      setFilesStatus(`Đang gửi file "${name}" tới ${targets.length} máy đích (${scope}) — ${sendOpenSuffix()}…`, "", true);
      updateFilesPanel();
      try {
        const res = await postApi(
          `/api/action/send-from-folder?filename=${encodeURIComponent(name)}&open=${sendOpenMode}&${tq}`);
        const msg = `Đã gửi "${name}" tới ${res.sent ?? targets.length} máy (${scope}) — file vào Desktop\\BaiTap, ${sendOpenSuffix()}.`;
        setFilesStatus(msg, "ok", true);
        addLog("info", msg);
      } catch (err) {
        const msg = `Chưa gửi được file "${name}": ${err.message}`;
        setFilesStatus(msg, "error");
        addLog("alert", `Lỗi gửi file "${name}" từ thư mục gửi: ${err.message}`);
      } finally {
        pathsBusy = false;
        updateFilesPanel();
      }
    }

    // Send the whole chosen send folder, subfolders included, keeping the
    // folder structure on the student PCs (Desktop\BaiTap).
    async function sendWholeFolder() {
      if (pathsBusy) return;
      const targets = getTargetStations();
      const scope = commandScopeText();
      if (!liveMode || forceDemoPreview) {
        if (!targets.length) {
          const msg = "[Demo] Không mô phỏng gửi cả thư mục: không có máy mẫu trực tuyến trong phạm vi hiện tại.";
          setFilesStatus(msg, "error"); addLog("alert", msg); return;
        }
        const msg = `[Demo] Đã mô phỏng gửi cả thư mục mẫu ${DEMO_SEND_DIR} (${DEMO_SEND_FILES.length} file giả) tới ${targets.length} máy mẫu (${scope}), giữ cấu trúc thư mục con — ${sendOpenSuffix()}; không đọc/gửi thư mục thật.`;
        setFilesStatus(msg, "ok", true); addLog("info", msg);
        return;
      }
      if (!filePaths.send_dir) {
        const msg = "Chưa chọn thư mục gửi — thầy bấm Chọn thư mục ở trên để chọn thư mục chứa bài, rồi bấm Gửi cả thư mục.";
        setFilesStatus(msg, "error");
        addLog("alert", msg);
        return;
      }
      if (!targets.length) {
        const msg = "Không gửi được cả thư mục: không có máy nào đang kết nối trong phạm vi hiện tại.";
        setFilesStatus(msg, "error");
        addLog("alert", msg);
        return;
      }
      const tq = targetQueryParam(targets);
      if (!tq) {
        const msg = "Không gửi được cả thư mục: danh sách máy đích trống.";
        setFilesStatus(msg, "error");
        addLog("alert", msg);
        return;
      }
      pathsBusy = true;
      const startMsg = `Đang gửi cả thư mục "${filePaths.send_dir}" tới ${targets.length} máy đích (${scope}), giữ nguyên cấu trúc thư mục con — ${sendOpenSuffix()}…`;
      setFilesStatus(startMsg, "", true);
      addLog("info", startMsg);
      updateFilesPanel();
      try {
        const res = await postApi(`/api/action/send-folder?${tq}&open=${sendOpenMode}`);
        const files = Number(res && res.files);
        const bytes = Number(res && res.bytes);
        const detail = Number.isFinite(files)
          ? `${files} file${Number.isFinite(bytes) && bytes > 0 ? ` · ${formatBytes(bytes)}` : ""}`
          : "toàn bộ thư mục";
        const serverMsg = res && typeof res.message === "string" ? res.message.trim() : "";
        const msg = `Đã gửi cả thư mục: ${detail} tới ${targets.length} máy đích (${scope}) — vào Desktop\\BaiTap, giữ nguyên cấu trúc, ${sendOpenSuffix()}.${serverMsg ? ` ${serverMsg}` : ""}`;
        setFilesStatus(msg, "ok", true);
        addLog("info", msg);
      } catch (err) {
        const msg = `Chưa gửi được cả thư mục "${filePaths.send_dir}": ${err.message}`;
        setFilesStatus(msg, "error", true);
        addLog("alert", msg);
      } finally {
        pathsBusy = false;
        updateFilesPanel();
      }
    }

    function setExamCollect(on) {
      examCollect = !!on;
      updateFilesPanel();
      addLog(examCollect ? "alert" : "info", `${!liveMode || forceDemoPreview ? "[Demo] " : ""}` + (examCollect
        ? "Đã BẬT chế độ kiểm tra: lần thu bài tới, lưu và kiểm chứng xong sẽ tự xóa bài trong Desktop\\NopBai trên máy học sinh"
        : "Đã tắt chế độ kiểm tra: thu bài thường, bài vẫn còn trên máy học sinh"));
    }

