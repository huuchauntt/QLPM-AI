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
      const okBtn = document.getElementById("qlpm-dialog-ok");
      if (!modal || !titleEl || !msgEl || !cancelBtn || !okBtn) {
        return Promise.resolve(false);
      }
      _dialogLastFocus = document.activeElement;
      _dialogIsConfirm = !!showCancel;
      titleEl.textContent = title;
      msgEl.textContent = message;
      okBtn.textContent = confirmText;
      cancelBtn.textContent = cancelText;
      cancelBtn.style.display = showCancel ? "" : "none";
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
      danger = false,
    } = {}) {
      return openDialogModal({
        title,
        message,
        confirmText,
        cancelText,
        danger,
        showCancel: true,
      });
    }
