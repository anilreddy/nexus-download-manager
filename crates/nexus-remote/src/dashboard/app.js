(() => {
  "use strict";
  const byId = (id) => document.getElementById(id);
  const state = { token: "", downloads: [], controller: null, reconnect: null };
  const authHeaders = () => state.token ? { "x-nexus-auth": state.token } : {};

  function message(text, error = false) {
    byId("message").textContent = text;
    byId("message").classList.toggle("error", error);
  }

  function connection(online) {
    byId("connection").textContent = online ? "Connected" : "Disconnected";
    byId("connection").classList.toggle("online", online);
  }

  async function api(path, options = {}) {
    const headers = { ...authHeaders(), ...(options.headers || {}) };
    if (options.body) headers["content-type"] = "application/json";
    const response = await fetch(path, { ...options, headers });
    if (!response.ok) {
      let detail = `Request failed (${response.status})`;
      try {
        const body = await response.json();
        if (body.error && body.error.message) detail = body.error.message;
      } catch (_) { /* keep the safe status message */ }
      throw new Error(detail);
    }
    return response.status === 204 ? null : response.json();
  }

  function formatBytes(value) {
    if (!Number.isFinite(value) || value <= 0) return "0 B";
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    const index = Math.min(Math.floor(Math.log(value) / Math.log(1024)), units.length - 1);
    return `${(value / (1024 ** index)).toFixed(index ? 1 : 0)} ${units[index]}`;
  }

  function action(id, label, operation, danger = false) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    if (danger) button.className = "danger";
    button.addEventListener("click", async () => {
      button.disabled = true;
      try {
        await api(`/api/v1/downloads/${encodeURIComponent(id)}/${operation}`, { method: "POST" });
        message(`${label} requested`);
        await refresh();
      } catch (error) { message(error.message, true); }
      button.disabled = false;
    });
    return button;
  }

  function render() {
    const filter = byId("filter").value;
    const visible = state.downloads.filter((download) => {
      if (!filter) return true;
      if (filter === "active") return ["initializing", "downloading"].includes(download.status);
      if (filter === "queued") return ["pending", "queued"].includes(download.status);
      return download.status === filter;
    });
    const body = byId("downloads");
    body.replaceChildren();
    for (const download of visible) {
      const row = document.createElement("tr");
      const name = document.createElement("td");
      name.textContent = download.filename;
      const status = document.createElement("td");
      status.textContent = download.status.replaceAll("_", " ");
      const progress = document.createElement("td");
      const bar = document.createElement("progress");
      bar.max = 100; bar.value = download.progress_percent;
      const label = document.createElement("span");
      label.textContent = ` ${download.progress_percent}% · ${formatBytes(download.downloaded_bytes)}`;
      progress.append(bar, label);
      const speed = document.createElement("td");
      speed.textContent = formatBytes(download.download_speed_bps);
      const actions = document.createElement("td");
      actions.className = "actions";
      if (["initializing", "downloading"].includes(download.status)) {
        actions.append(action(download.id, "Pause", "pause"));
      } else if (!["completed", "cancelled"].includes(download.status)) {
        actions.append(action(download.id, "Resume", "resume"));
      }
      if (!["completed", "cancelled"].includes(download.status)) {
        actions.append(action(download.id, "Cancel", "cancel", true));
      }
      row.append(name, status, progress, speed, actions);
      body.append(row);
    }
    if (!visible.length) {
      const row = document.createElement("tr");
      const cell = document.createElement("td");
      cell.colSpan = 5; cell.textContent = "No downloads match this filter.";
      row.append(cell); body.append(row);
    }
    const active = state.downloads.filter((d) => ["initializing", "downloading"].includes(d.status)).length;
    const queued = state.downloads.filter((d) => ["pending", "queued"].includes(d.status)).length;
    const completed = state.downloads.filter((d) => d.status === "completed").length;
    const speed = state.downloads.reduce((sum, d) => sum + d.download_speed_bps, 0);
    byId("total").textContent = state.downloads.length;
    byId("active").textContent = active;
    byId("queued").textContent = queued;
    byId("completed").textContent = completed;
    byId("speed").textContent = formatBytes(speed);
  }

  async function refresh() {
    if (!state.token) return;
    try {
      const list = await api("/api/v1/downloads?limit=100");
      state.downloads = list.downloads;
      connection(true);
      render();
    } catch (error) {
      connection(false);
      message(error.message, true);
    }
  }

  async function listen() {
    if (!state.token) return;
    if (state.controller) state.controller.abort();
    const controller = new AbortController();
    state.controller = controller;
    try {
      const response = await fetch("/api/v1/events", { headers: authHeaders(), signal: controller.signal });
      if (!response.ok || !response.body) throw new Error("Live status is unavailable");
      connection(true);
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        let boundary;
        while ((boundary = buffer.indexOf("\n\n")) >= 0) {
          const block = buffer.slice(0, boundary);
          buffer = buffer.slice(boundary + 2);
          const data = block.split("\n").find((line) => line.startsWith("data: "));
          if (data) {
            try { JSON.parse(data.slice(6)); } catch (_) { /* ignore malformed event data */ }
            await refresh();
          }
        }
      }
    } catch (error) {
      if (controller.signal.aborted) return;
      connection(false);
      message("Live status disconnected; retrying", true);
    } finally {
      if (state.controller === controller && state.token) {
        state.reconnect = setTimeout(listen, 2000);
      }
    }
  }

  byId("connect-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (state.reconnect) clearTimeout(state.reconnect);
    state.token = byId("token").value.trim();
    if (!state.token) { message("Enter a management token", true); return; }
    await refresh();
    if (state.token) listen();
  });
  byId("disconnect").addEventListener("click", () => {
    if (state.reconnect) clearTimeout(state.reconnect);
    if (state.controller) state.controller.abort();
    state.token = ""; state.downloads = []; byId("token").value = "";
    connection(false); render(); message("Disconnected");
  });
  byId("filter").addEventListener("change", render);
  byId("add-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const payload = {
      source: byId("source").value.trim(),
      filename: byId("filename").value.trim() || null,
      destination: byId("destination").value.trim() || null,
      protocol: null,
    };
    try {
      await api("/api/v1/downloads", { method: "POST", body: JSON.stringify(payload) });
      byId("add-form").reset(); message("Download added"); await refresh();
    } catch (error) { message(error.message, true); }
  });
  connection(false); render();
})();
