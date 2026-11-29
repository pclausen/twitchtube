import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import vm from "node:vm";

const source = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), "chrome.js"), "utf8");

class FakeElement {
  constructor(tag) {
    this.tagName = String(tag).toUpperCase();
    this.children = [];
    this.parent = null;
    this.listeners = new Map();
    this.attributes = {};
    this.dataset = {};
    this.className = "";
    this.textContent = "";
    this.value = "";
    this.disabled = false;
    this.tabIndex = 0;
    this.type = "";
    this.title = "";
  }

  append(...children) {
    for (const child of children) {
      child.parent = this;
      this.children.push(child);
    }
  }

  replaceChildren(...children) {
    this.children = [];
    this.append(...children);
  }

  setAttribute(name, value) {
    this.attributes[name] = String(value);
  }

  getAttribute(name) {
    return this.attributes[name] ?? null;
  }

  addEventListener(type, handler) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(handler);
  }

  dispatch(type, extra = {}) {
    const event = {
      type,
      target: this,
      defaultPrevented: false,
      propagationStopped: false,
      preventDefault() {
        this.defaultPrevented = true;
      },
      stopPropagation() {
        this.propagationStopped = true;
      },
      ...extra,
    };
    let node = this;
    while (node) {
      for (const handler of [...(node.listeners.get(type) ?? [])]) {
        handler(event);
        if (event.propagationStopped) break;
      }
      if (event.propagationStopped) break;
      node = node.parent;
    }
    return event;
  }

  click() {
    return this.dispatch("click");
  }

  scrollIntoView() {}

  querySelector(selector) {
    const classes = selector
      .trim()
      .split(".")
      .filter(Boolean);
    const matches = (element) => classes.every((name) => element.className.split(/\s+/).includes(name));
    const visit = (element) => {
      for (const child of element.children) {
        if (matches(child)) return child;
        const found = visit(child);
        if (found) return found;
      }
      return null;
    };
    return visit(this);
  }
}

function createElement(tag) {
  return new FakeElement(tag);
}

function tab(id, title, url, active = false, extra = {}) {
  return {
    id,
    title,
    url,
    loading: false,
    canGoBack: false,
    muted: false,
    active,
    ...extra,
  };
}

function createChrome({ listTabs = [], handlers = {} } = {}) {
  const calls = [];
  const commandHandlers = { list_tabs: () => listTabs, ...handlers };
  const listeners = new Map();
  const elements = {
    tabs: createElement("div"),
    "new-tab": createElement("button"),
    back: createElement("button"),
    reload: createElement("button"),
    address: createElement("input"),
    status: createElement("div"),
  };
  const document = {
    activeElement: null,
    getElementById: (id) => elements[id] ?? null,
    createElement,
    addEventListener(type, handler) {
      if (!this.listeners.has(type)) this.listeners.set(type, []);
      this.listeners.get(type).push(handler);
    },
    listeners: new Map(),
  };
  const window = {
    addEventListener(type, handler) {
      if (!this.listeners.has(type)) this.listeners.set(type, []);
      this.listeners.get(type).push(handler);
    },
    listeners: new Map(),
  };
  const errors = [];
  const console = { error: (...args) => errors.push(args), log: () => {} };

  const tauri = {
    core: {
      invoke: async (command, args = {}) => {
        calls.push({ command: String(command), args: { ...args } });
        if (Object.prototype.hasOwnProperty.call(commandHandlers, command)) {
          return commandHandlers[command](args);
        }
        return undefined;
      },
    },
    event: {
      listen: async (name, handler) => {
        if (!listeners.has(name)) listeners.set(name, []);
        listeners.get(name).push(handler);
        return () => {};
      },
    },
  };
  window.__TAURI__ = tauri;

  vm.runInNewContext(source, vm.createContext({ window, document, console }));

  const flush = async () => {
    for (let i = 0; i < 4; i += 1) {
      await new Promise((resolve) => setImmediate(resolve));
    }
  };

  return {
    elements,
    calls,
    errors,
    flush,
    emit(name, payload) {
      for (const handler of listeners.get(name) ?? []) handler({ payload });
    },
    async start({ domContentLoadedAlreadyFired = false } = {}) {
      if (!domContentLoadedAlreadyFired) {
        for (const handler of window.listeners.get("DOMContentLoaded") ?? []) handler();
      }
      await flush();
    },
    key(props) {
      const event = { preventDefault() {}, ...props };
      for (const handler of document.listeners.get("keydown") ?? []) handler(event);
      return event;
    },
    commands(name) {
      return calls.filter((call) => call.command === name);
    },
  };
}

function findChild(element, className) {
  return element.children.find((child) => child.className.split(/\s+/).includes(className));
}

test("startup shows the Twitch tab and [+] creates and activates a second tab", async () => {
  const chrome = createChrome({ listTabs: [tab(1, "Twitch", "https://www.twitch.tv", true)] });
  await chrome.start();

  assert.equal(chrome.elements.tabs.children.length, 1);
  assert.match(chrome.elements.tabs.children[0].className, /(^|\s)active(\s|$)/);

  chrome.elements["new-tab"].click();
  await chrome.flush();

  assert.deepEqual(chrome.commands("create_tab"), [{ command: "create_tab", args: {} }]);

  chrome.emit("tabs-changed", [
    tab(1, "Twitch", "https://www.twitch.tv", false),
    tab(2, "Twitch", "https://www.twitch.tv", true),
  ]);
  chrome.emit("active-tab-changed", 2);
  await chrome.flush();

  assert.equal(chrome.elements.tabs.children.length, 2);
  assert.doesNotMatch(chrome.elements.tabs.children[0].className, /(^|\s)active(\s|$)/);
  assert.match(chrome.elements.tabs.children[1].className, /(^|\s)active(\s|$)/);
});

test("startup hydrates tabs when DOMContentLoaded has already fired", async () => {
  const chrome = createChrome({ listTabs: [tab(1, "Twitch", "https://www.twitch.tv", true)] });
  await chrome.start({ domContentLoadedAlreadyFired: true });

  assert.equal(chrome.commands("list_tabs").length, 1);
  assert.equal(chrome.elements.tabs.children.length, 1);
  assert.match(chrome.elements.tabs.children[0].className, /(^|\s)active(\s|$)/);
});

test("chrome capability allows listening for tab events", () => {
  const capability = JSON.parse(
    readFileSync(
      path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "capabilities", "default.json"),
      "utf8",
    ),
  );
  assert.ok(capability.permissions.includes("core:event:default"));
  assert.deepEqual(capability.webviews, ["chrome"]);
});

test("clicking a tab's close button closes that tab without activating it", async () => {
  const chrome = createChrome({
    listTabs: [
      tab(1, "First", "https://www.twitch.tv/one", true),
      tab(2, "Second", "https://www.twitch.tv/two", false),
    ],
  });
  await chrome.start();

  findChild(chrome.elements.tabs.children[1], "tab-close").click();
  await chrome.flush();

  assert.deepEqual(chrome.commands("close_tab"), [{ command: "close_tab", args: { id: 2 } }]);
  assert.equal(chrome.commands("activate_tab").length, 0);
});

test("a tab created by [+] stays interactive for mute and close", async () => {
  const chrome = createChrome({ listTabs: [tab(1, "First", "https://www.twitch.tv/one", true)] });
  await chrome.start();

  chrome.elements["new-tab"].click();
  await chrome.flush();
  chrome.emit("tabs-changed", [
    tab(1, "First", "https://www.twitch.tv/one", false),
    tab(2, "Second", "https://www.twitch.tv/two", true),
  ]);
  chrome.emit("active-tab-changed", 2);
  await chrome.flush();

  const created = chrome.elements.tabs.children[1];
  findChild(created, "tab-mute").click();
  findChild(created, "tab-close").click();
  await chrome.flush();

  assert.deepEqual(chrome.commands("set_tab_muted"), [
    { command: "set_tab_muted", args: { id: 2, muted: true } },
  ]);
  assert.deepEqual(chrome.commands("close_tab"), [{ command: "close_tab", args: { id: 2 } }]);
});

test("muting a background tab does not activate it", async () => {
  const chrome = createChrome({
    listTabs: [
      tab(1, "First", "https://www.twitch.tv/one", true),
      tab(2, "Second", "https://www.twitch.tv/two", false),
    ],
  });
  await chrome.start();

  const second = chrome.elements.tabs.children[1];
  findChild(second, "tab-mute").click();
  await chrome.flush();

  assert.deepEqual(chrome.commands("set_tab_muted"), [
    { command: "set_tab_muted", args: { id: 2, muted: true } },
  ]);
  assert.equal(chrome.commands("activate_tab").length, 0);
  assert.match(chrome.elements.tabs.children[0].className, /(^|\s)active(\s|$)/);

  chrome.emit("tab-updated", tab(2, "Second", "https://www.twitch.tv/two", false, { muted: true }));
  await chrome.flush();
  assert.equal(findChild(chrome.elements.tabs.children[1], "tab-mute").getAttribute("aria-pressed"), "true");
});
