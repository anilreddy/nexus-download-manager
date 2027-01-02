/* BloodFlow extension background worker. */
(() => {
  "use strict";
  const bridge = globalThis.NexusBridge;
  const api = bridge.api;
  let settings = { token: "", port: 0, queueId: "", categoryId: "", destination: "", intercept: false };
  const inFlight = new Set();

  async function refreshSettings() { settings = await bridge.loadSettings(); }

  // Transfer actual browser downloads to BloodFlow only when the user enables interception.
  // Keep the browser transfer alive unless the authenticated local bridge accepts it.
  api.downloads.onCreated.addListener((item) => {
    if (!settings.intercept || !item || !item.url || inFlight.has(item.id)) return;
    if (!bridge.httpUrl(item.url)) return;
    inFlight.add(item.id);
    const payload = bridge.downloadPayload(settings, item.url, "GET", "download");
    payload.download.filename = item.filename ? item.filename.split(/[\\/]/).pop() : null;
    bridge.request(settings, "/v1/download", payload.download)
      .then(() => api.downloads.cancel(item.id))
      .catch(() => {})
      .finally(() => inFlight.delete(item.id));
  });

  api.contextMenus.onClicked.addListener((info) => {
    if (info.menuItemId !== "nexus-send-link") return;
    const url = info.linkUrl || info.pageUrl;
    if (!url) return;
    const payload = bridge.downloadPayload(settings, url, "GET", "main_frame");
    payload.download.filename = null;
    bridge.request(settings, "/v1/download", payload.download).catch(() => {});
  });

  api.runtime.onInstalled.addListener(() => {
    api.contextMenus.create({ id: "nexus-send-link", title: "Send link to BloodFlow", contexts: ["link", "page", "selection"] });
    refreshSettings().catch(() => {});
  });
  api.storage.onChanged.addListener((changes, area) => {
    if (area === "local" && changes.nexusBridgeSettings) refreshSettings().catch(() => {});
  });
  api.runtime.onMessage.addListener((message) => {
    if (message && message.type === "nexus-settings-changed") refreshSettings().catch(() => {});
  });
  refreshSettings().catch(() => {});
})();
