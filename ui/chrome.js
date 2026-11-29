(() => {
  "use strict";

  const api = window.__TAURI__;
  const invoke = api?.core?.invoke;
  const listen = api?.event?.listen;

  const elements = {
    tabs: document.getElementById("tabs"),
    newTab: document.getElementById("new-tab"),
    back: document.getElementById("back"),
    reload: document.getElementById("reload"),
    address: document.getElementById("address"),
    status: document.getElementById("status"),
  };

  let tabs = [];
  let activeId = null;

  function activeTab() {
    return tabs.find((tab) => tab.id === activeId) ?? null;
  }

  function setStatus(message) {
    elements.status.textContent = message ?? "";
  }

  async function call(command, args = {}) {
    if (!invoke) {
      setStatus("Tauri API unavailable");
      return undefined;
    }
    try {
      const result = await invoke(command, args);
      setStatus("");
      return result;
    } catch (error) {
      setStatus(String(error));
      console.error(command, error);
      return undefined;
    }
  }

  function renderTabs() {
    elements.tabs.replaceChildren();

    for (const tab of tabs) {
      const button = document.createElement("div");
      button.className = `tab${tab.id === activeId ? " active" : ""}`;
      button.dataset.id = String(tab.id);
      button.title = tab.title || "Twitch";
      button.setAttribute("role", "button");
      button.tabIndex = 0;

      if (tab.id === activeId && tab.loading) {
        const spinner = document.createElement("span");
        spinner.className = "loading-dot";
        spinner.title = "Loading";
        button.append(spinner);
      }

      const title = document.createElement("span");
      title.className = "tab-title";
      title.textContent = tab.title || "Twitch";
      button.append(title);

      const close = document.createElement("button");
      close.className = "tab-close";
      close.type = "button";
      close.textContent = "×";
      close.title = "Close tab";
      close.setAttribute("aria-label", `Close ${tab.title || "tab"}`);
      close.addEventListener("click", (event) => {
        event.stopPropagation();
        closeTab(tab.id);
      });
      close.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.stopPropagation();
        }
      });
      button.append(close);

      // Mute sits next to close and never activates the tab.
      const mute = document.createElement("button");
      mute.className = `tab-mute${tab.muted ? " muted" : ""}`;
      mute.type = "button";
      mute.textContent = tab.muted ? "\u{1F507}" : "\u{1F50A}";
      mute.title = tab.muted ? "Unmute tab" : "Mute tab";
      mute.setAttribute("aria-label", `${mute.title}: ${tab.title || "tab"}`);
      mute.setAttribute("aria-pressed", String(Boolean(tab.muted)));
      mute.addEventListener("click", async (event) => {
        event.stopPropagation();
        const current = tabs.find((entry) => entry.id === tab.id);
        const next = !(current?.muted ?? tab.muted);
        updateTab({ id: tab.id, muted: next });
        try {
          await invoke("set_tab_muted", { id: tab.id, muted: next });
          setStatus("");
        } catch (error) {
          updateTab({ id: tab.id, muted: !next });
          setStatus(String(error));
          console.error("set_tab_muted", error);
        }
      });
      mute.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.stopPropagation();
        }
      });
      button.append(mute);

      button.addEventListener("click", () => activateTab(tab.id));
      button.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          activateTab(tab.id);
        }
      });

      elements.tabs.append(button);
    }

    const activeElement = elements.tabs.querySelector(".tab.active");
    if (activeElement) {
      activeElement.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }

  function renderToolbar() {
    const active = activeTab();
    if (document.activeElement !== elements.address) {
      elements.address.value = active?.url ?? "";
    }
    elements.back.disabled = !active?.canGoBack;
    elements.reload.disabled = !active;
  }

  function render() {
    renderTabs();
    renderToolbar();
  }

  function setTabs(nextTabs) {
    tabs = Array.isArray(nextTabs) ? nextTabs : [];
    render();
  }

  function updateTab(updated) {
    if (!updated || updated.id == null) {
      return;
    }

    const index = tabs.findIndex((tab) => tab.id === updated.id);
    if (index === -1) {
      tabs.push(updated);
    } else {
      tabs[index] = { ...tabs[index], ...updated };
    }

    if (updated.active) {
      activeId = updated.id;
    }

    render();
  }

  async function createTab(url) {
    const created = await call("create_tab", url ? { url } : {});
    if (created) {
      activeId = created.id;
      updateTab(created);
    }
  }

  async function closeTab(id) {
    await call("close_tab", { id });
  }

  async function activateTab(id) {
    if (id === activeId) {
      return;
    }
    await call("activate_tab", { id });
    activeId = id;
    render();
  }

  async function navigate() {
    if (activeId == null) {
      return;
    }
    await call("navigate", { id: activeId, url: elements.address.value });
  }

  async function reload() {
    if (activeId == null) {
      return;
    }
    await call("reload", { id: activeId });
  }

  async function goBack() {
    if (activeId == null) {
      return;
    }
    await call("go_back", { id: activeId });
  }

  async function init() {
    if (!listen) {
      setStatus("Tauri events unavailable");
      return;
    }

    await listen("tabs-changed", (event) => setTabs(event.payload));
    await listen("tab-updated", (event) => updateTab(event.payload));
    await listen("active-tab-changed", (event) => {
      activeId = event.payload ?? null;
      render();
    });
    await listen("open-tab", (event) => {
      const url = event.payload;
      if (typeof url === "string" && url.length > 0) {
        createTab(url);
      }
    });

    const initialTabs = await call("list_tabs");
    if (initialTabs) {
      setTabs(initialTabs);
      activeId = initialTabs.find((tab) => tab.active)?.id ?? initialTabs[0]?.id ?? null;
      render();
    }
  }

  elements.newTab.addEventListener("click", () => createTab());
  elements.back.addEventListener("click", goBack);
  elements.reload.addEventListener("click", reload);
  elements.address.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      navigate();
    }
  });
  elements.address.addEventListener("blur", renderToolbar);
  elements.address.addEventListener("focus", () => elements.address.select());

  document.addEventListener("keydown", (event) => {
    const modifier = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();

    if (modifier && key === "t") {
      event.preventDefault();
      createTab();
    } else if (modifier && key === "w" && activeId != null) {
      event.preventDefault();
      closeTab(activeId);
    } else if (modifier && key === "r") {
      event.preventDefault();
      reload();
    } else if (event.altKey && event.key === "ArrowLeft") {
      event.preventDefault();
      goBack();
    }
  });

  init().catch((error) => {
    setStatus(String(error));
    console.error("init", error);
  });
})();
