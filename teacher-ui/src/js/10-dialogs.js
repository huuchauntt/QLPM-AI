    // Custom accessible notice & confirmation modal (replaces native alert/confirm)
    let _dialogResolver = null;
    let _dialogLastFocus = null;
    let _dialogIsConfirm = false;

    function isDialogModalOpen() {
      const modal = document.getElementById("qlpm-dialog-modal");
      return !!(modal && !modal.classList.contains("hidden"));
    }

    function resolveDialogModal(result) {
      const modal = document.getElementById("qlpm-dialog-modal");
      if (modal) modal.classList.add("hidden");
      const resolver = _dialogResolver;
      _dialogResolver = null;
      const lastFocus = _dialogLastFocus;
      _dialogLastFocus = null;
      if (lastFocus && typeof lastFocus.focus === "function") {
        try { lastFocus.focus(); } catch (e) {}
      }
      if (resolver) resolver(result);
    }

    function openDialogModal({
      title = "Thông báo",
      message = "",
      confirmText = "Xác nhận",
      cancelText = "Hủy",
      extraText = "",
      danger = false,
      showCancel = true,
    }) {
      // If a previous dialog is still open, close it safely first.
      if (_dialogResolver) resolveDialogModal(false);
      const modal = document.getElementById("qlpm-dialog-modal");
      const headerEl = document.getElementById("qlpm-dialog-header");
      const titleEl = document.getElementById("qlpm-dialog-title");
      const msgEl = document.getElementById("qlpm-dialog-message");
      const cancelBtn = document.getElementById("qlpm-dialog-cancel");
      const extraBtn = document.getElementById("qlpm-dialog-extra");
      const okBtn = document.getElementById("qlpm-dialog-ok");
      if (!modal || !titleEl || !msgEl || !cancelBtn || !okBtn) {
        return Promise.resolve(false);
      }
      _dialogLastFocus = document.activeElement;
      _dialogIsConfirm = !!showCancel;
      const demoDialog = typeof liveMode !== "undefined"
        && (!liveMode || (typeof forceDemoPreview !== "undefined" && forceDemoPreview));
      titleEl.textContent = demoDialog && showCancel && !String(title).startsWith("[Demo]")
        ? `[Demo] ${title}` : title;
      msgEl.textContent = demoDialog && showCancel
        ? `${message}\n\nDemo · dữ liệu giả: xác nhận chỉ mô phỏng trên máy mẫu, không chạm máy thật.`
        : message;
      okBtn.textContent = confirmText;
      cancelBtn.textContent = cancelText;
      cancelBtn.style.display = showCancel ? "" : "none";
      // Optional third choice (resolves "extra"), e.g. leaving a room
      // with temporary locks: unlock-then-leave / keep-and-leave / stay.
      // Hidden unless the caller asks for it, so plain confirm/notice
      // dialogs keep their exact two/one-button behaviour.
      if (extraBtn) {
        extraBtn.textContent = extraText || "Lựa chọn khác";
        extraBtn.classList.toggle("hidden", !extraText);
        extraBtn.style.display = extraText ? "" : "none";
      }
      if (headerEl) {
        headerEl.classList.toggle("qlpm-dialog-header-danger", !!danger);
      }
      okBtn.classList.toggle("qlpm-dialog-btn-danger", !!danger);
      modal.classList.remove("hidden");
      setTimeout(() => {
        try {
          if (danger && showCancel) cancelBtn.focus();
          else okBtn.focus();
        } catch (e) {}
      }, 0);
      return new Promise((resolve) => {
        _dialogResolver = resolve;
      });
    }

    function showNoticeModal({ title = "Thông báo", message = "", okText = "Đã hiểu" } = {}) {
      return openDialogModal({
        title,
        message,
        confirmText: okText,
        showCancel: false,
        danger: false,
      }).then(() => undefined);
    }

    function showConfirmModal({
      title = "Xác nhận thao tác",
      message = "",
      confirmText = "Xác nhận",
      cancelText = "Hủy",
      extraText = "",
      danger = false,
    } = {}) {
      return openDialogModal({
        title,
        message,
        confirmText,
        cancelText,
        extraText,
        danger,
        showCancel: true,
      });
    }
