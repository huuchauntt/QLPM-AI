    const STORAGE_KEY = "qlpm_ai_custom_layout_v1";
    const LIVE_LAYOUT_KEY = "qlpm_ai_live_layout_v1";
    const API_BASE = window.location.protocol.startsWith("http") ? "" : "http://127.0.0.1:8787";
    // Per-run API token embedded by the teacher server when it serves this page.
    const QLPM_TOKEN = (() => {
      const embedded = "__QLPM_TOKEN__";
      return embedded.startsWith("__QLPM") ? (window.QLPM_API_TOKEN || "") : embedded;
    })();
    function authHeaders(extra = {}) {
      return { ...extra, "X-QLPM-Token": QLPM_TOKEN };
    }

