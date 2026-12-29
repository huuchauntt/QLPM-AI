    const STORAGE_KEY = "qlpm_ai_custom_layout_v1";
    const LIVE_LAYOUT_KEY = "qlpm_ai_live_layout_v1";
    const MOBILE_TOKEN_KEY = "qlpm_mobile_token_v1";
    const API_BASE = window.location.protocol.startsWith("http") ? "" : "http://127.0.0.1:8787";
    const CLIENT_MODE = (() => {
      const m = "__QLPM_CLIENT_MODE__";
      return m.startsWith("__QLPM") ? "desktop" : m;
    })();
    const IS_MOBILE_LAN = CLIENT_MODE === "mobile";

    function safeSessionGet(key) {
      try { return window.sessionStorage ? window.sessionStorage.getItem(key) : ""; } catch (e) { return ""; }
    }
    function safeSessionSet(key, value) {
      try { if (window.sessionStorage) window.sessionStorage.setItem(key, value); } catch (e) {}
    }
    function safeSessionRemove(key) {
      try { if (window.sessionStorage) window.sessionStorage.removeItem(key); } catch (e) {}
    }

    // Per-run API token embedded by the teacher server on desktop localhost only.
    // On Mobile Wi-Fi LAN, the server strips this placeholder and requires PIN login.
    const DESKTOP_QLPM_TOKEN = (() => {
      if (IS_MOBILE_LAN) return "";
      const embedded = "__QLPM_TOKEN__";
      return embedded.startsWith("__QLPM") ? (window.QLPM_API_TOKEN || "") : embedded;
    })();
    let currentApiToken = IS_MOBILE_LAN ? (safeSessionGet(MOBILE_TOKEN_KEY) || "") : DESKTOP_QLPM_TOKEN;

    function setApiToken(token) {
      currentApiToken = String(token || "");
      if (IS_MOBILE_LAN) {
        if (currentApiToken) safeSessionSet(MOBILE_TOKEN_KEY, currentApiToken);
        else safeSessionRemove(MOBILE_TOKEN_KEY);
      }
    }
    function clearApiToken() {
      currentApiToken = "";
      if (IS_MOBILE_LAN) safeSessionRemove(MOBILE_TOKEN_KEY);
    }
    function authHeaders(extra = {}) {
      return { ...extra, "X-QLPM-Token": currentApiToken };
    }
