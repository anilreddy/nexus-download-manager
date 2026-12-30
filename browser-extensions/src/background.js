/* NEXUS extension background worker. */
(() => {
  "use strict";

  const bridge = globalThis.NexusBridge;
  const api = bridge.api;
  let settings = {
    token: "", port: 0, queueId: "", categoryId: "", destination: "", intercept: false
  };
  const pending = new Map();

  async function refreshSettings() {
    settings = await bridge.loadSettings();
  }

  function capturePayload(details) {
    return bridge.downloadPayload(settings, details.url, details.method, details.type);
  }

  api.webRequest.onBeforeRequest.addListener((details) => {
    if (!settings.intercept || details.tabId < 0 || details.type !== "main_frame") {
      return;
    }
    // Keep a bounded local capture buffer. The native bridge is contacted only
    // for this navigation capture; context-menu submission remains explicit.
    if (pending.size >= 128) {
      pending.clear();
    }
    pending.set(details.requestId, {
      url: details.url,
      method: details.method,
      type: details.type,
      tabId: details.tabId
    });
    bridge.request(settings, "/v1/capture", capturePayload(details)).catch(() => {
      // A disconnected bridge is not a reason to expose request metadata in
      // console logs or to retry sensitive request data automatically.
    });
  }, { urls: ["http://*/*", "https://*/*"] });

  api.contextMenus.onClicked.addListener((info) => {
    if (info.menuItemId !== "nexus-send-link") {
      return;
    }
    const url = info.linkUrl || info.pageUrl;
    if (!url) {
      return;
    }
    const payload = bridge.downloadPayload(settings, url, "GET", "main_frame");
    payload.download.filename = null;
    bridge.request(settings, "/v1/download", payload.download).catch(() => {});
  });

  api.runtime.onInstalled.addListener(() => {
    api.contextMenus.create({
      id: "nexus-send-link",
      title: "Send link to NEXUS",
      contexts: ["link", "page", "selection"]
    });
    refreshSettings().catch(() => {});
  });

  api.storage.onChanged.addListener((changes, area) => {
    if (area === "local" && changes.nexusBridgeSettings) {
      refreshSettings().catch(() => {});
    }
  });

  api.runtime.onMessage.addListener((message) => {
    if (message && message.type === "nexus-settings-changed") {
      refreshSettings().catch(() => {});
    }
  });

  refreshSettings().catch(() => {});
})();
