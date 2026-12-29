(() => {
  "use strict";

  const bridge = globalThis.NexusBridge;
  const fields = ["token", "port", "queueId", "categoryId", "destination", "intercept"];
  const status = document.getElementById("status");

  function show(message) {
    status.textContent = message;
  }

  async function load() {
    try {
      const settings = await bridge.loadSettings();
      for (const field of fields) {
        const input = document.getElementById(field);
        if (field === "intercept") {
          input.checked = settings.intercept;
        } else {
          input.value = settings[field];
        }
      }
    } catch (_) {
      show("Settings could not be loaded.");
    }
  }

  document.getElementById("save").addEventListener("click", async () => {
    const patch = {
      token: document.getElementById("token").value.trim(),
      port: Number(document.getElementById("port").value),
      queueId: document.getElementById("queueId").value.trim(),
      categoryId: document.getElementById("categoryId").value.trim(),
      destination: document.getElementById("destination").value.trim(),
      intercept: document.getElementById("intercept").checked
    };
    if (patch.token.length < 32 || !Number.isInteger(patch.port)
      || patch.port < 1 || patch.port > 65535) {
      show("Enter a valid token and loopback port.");
      return;
    }
    try {
      await bridge.saveSettings(patch);
      bridge.api.runtime.sendMessage({ type: "nexus-settings-changed" });
      show("Settings saved.");
    } catch (_) {
      show("Settings could not be saved.");
    }
  });

  load();
})();
