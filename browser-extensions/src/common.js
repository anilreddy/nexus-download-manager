/* Shared extension transport. No request headers or credentials are read. */
(() => {
  "use strict";

  const api = typeof browser !== "undefined" ? browser : chrome;
  const firefox = typeof browser !== "undefined";
  const storageKey = "nexusBridgeSettings";

  function invoke(object, method, ...args) {
    if (firefox) {
      try {
        return Promise.resolve(object[method](...args));
      } catch (error) {
        return Promise.reject(error);
      }
    }
    return new Promise((resolve, reject) => {
      object[method](...args, (result) => {
        const lastError = api.runtime && api.runtime.lastError;
        if (lastError) {
          reject(new Error(lastError.message));
        } else {
          resolve(result);
        }
      });
    });
  }

  async function loadSettings() {
    const values = await invoke(api.storage.local, "get", storageKey);
    const saved = values && values[storageKey] ? values[storageKey] : {};
    return {
      token: typeof saved.token === "string" ? saved.token : "",
      port: Number.isInteger(saved.port) ? saved.port : 0,
      queueId: typeof saved.queueId === "string" ? saved.queueId : "",
      categoryId: typeof saved.categoryId === "string" ? saved.categoryId : "",
      destination: typeof saved.destination === "string" ? saved.destination : "",
      intercept: saved.intercept === true
    };
  }

  async function saveSettings(patch) {
    const current = await loadSettings();
    const next = { ...current, ...patch };
    await invoke(api.storage.local, "set", { [storageKey]: next });
    return next;
  }

  function validSettings(settings) {
    return settings.token.length >= 32 && Number.isInteger(settings.port)
      && settings.port >= 1 && settings.port <= 65535;
  }

  async function request(settings, path, payload) {
    if (!validSettings(settings)) {
      throw new Error("BloodFlow bridge settings are incomplete");
    }
    const options = {
      method: payload === undefined ? "GET" : "POST",
      headers: {
        "X-Nexus-Auth": settings.token,
        "Content-Type": "application/json"
      }
    };
    if (payload !== undefined) {
      options.body = JSON.stringify(payload);
    }
    const response = await fetch(`http://127.0.0.1:${settings.port}${path}`, options);
    if (!response.ok) {
      throw new Error("BloodFlow bridge rejected the request");
    }
    return response.json();
  }

  function httpUrl(value) {
    try {
      const parsed = new URL(value);
      return parsed.protocol === "http:" || parsed.protocol === "https:";
    } catch (_) {
      return false;
    }
  }

  function downloadPayload(settings, url, method, resourceType) {
    if (!httpUrl(url)) {
      throw new Error("Only HTTP and HTTPS links can be sent");
    }
    return {
      download: {
        url,
        filename: null,
        queue_id: settings.queueId || null,
        category_id: settings.categoryId || null,
        destination: settings.destination || null,
        tags: [],
        duplicate_key: null,
        headers: {},
        approve_sensitive_headers: false
      },
      method: method || "GET",
      resource_type: resourceType || "other"
    };
  }

  globalThis.NexusBridge = {
    api,
    invoke,
    loadSettings,
    saveSettings,
    request,
    httpUrl,
    downloadPayload
  };
})();
