// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

// The `usrdeck` object of a page. START is replaced with what the item is like at first.
// docs/customize/usrdeck.d.ts describes it for people.
(() => {
  const start = START;
  const PATIENCE = 12000;
  // The daemon tells about these after a page asked for it.
  const TOPICS = ["system", "player", "sound", "deck", "input", "look", "profiles"];

  const listeners = new Map();
  const waiting = new Map();
  let last = 0;

  // WebView2 on Windows, WebKit on Linux.
  const host = window.chrome?.webview ?? window.webkit.messageHandlers.usrdeck;
  const post = (message) => host.postMessage(JSON.stringify(message));

  /** Sends something that has an answer. */
  const ask = (message) =>
    new Promise((done, refuse) => {
      const id = ++last;
      // Made here, so that it knows the line that asked.
      const problem = new Error();
      const fail = (message) => {
        problem.message = message;
        refuse(problem);
      };
      const timer = setTimeout(() => {
        waiting.delete(id);
        fail("usrdeck did not answer in time");
      }, PATIENCE);
      waiting.set(id, { done, fail, timer });
      post({ ...message, id });
    });
  const call = (name, value) =>
    ask({ type: "call", call: value === undefined ? { call: name } : { call: name, with: value } });
  const storage = (what, more) => ask({ type: "storage", do: what, ...more });

  const isTopic = (name) => TOPICS.includes(name) || name.startsWith("plugin:");
  const listen = (name, run) => {
    if (typeof run !== "function") throw new TypeError("usrdeck.on needs a function");
    const all = listeners.get(name) ?? [];
    listeners.set(name, [...all, run]);
    if (isTopic(name) && all.length === 0) {
      call("subscribe", { topics: [name] }).catch((error) => console.error(error.message));
    }
    return () => {
      const left = (listeners.get(name) ?? []).filter((other) => other !== run);
      if (left.length > 0) return void listeners.set(name, left);
      if (!listeners.delete(name) || !isTopic(name)) return;
      call("unsubscribe", { topics: [name] }).catch(() => {});
    };
  };
  const tell = (name, event) => {
    for (const run of listeners.get(name) ?? []) {
      try {
        run(event);
      } catch (error) {
        report(error);
      }
    }
  };

  const toBase64 = (bytes) => {
    let text = "";
    for (let at = 0; at < bytes.length; at += 0x8000) {
      text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
    }
    return btoa(text);
  };
  const fromBase64 = (text) => Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));

  const plugin = (id) =>
    new Proxy(Object.freeze({}), {
      get(_, name) {
        // So that `await usrdeck.plugins.lights` is not a call of `then`.
        if (typeof name !== "string" || name === "then") return undefined;
        if (name === "on") {
          return (event, run) =>
            listen(`plugin:${id}`, (told) => {
              if (told.name === event) run(told.with);
            });
        }
        return (value = null) => call("ask", { plugin: id, name, with: value });
      },
    });

  const usrdeck = {
    get place() { return start.place; },
    get width() { return start.width; },
    get height() { return start.height; },
    /** Only for routines: why it runs. */
    get event() { return structuredClone(start.event ?? null); },
    get settings() { return structuredClone(start.settings); },
    setSettings(settings) {
      start.settings = JSON.parse(JSON.stringify(settings));
      post({ type: "settings", settings: start.settings });
    },
    done() { post({ type: "done" }); },
    fail(message) { post({ type: "failed", message: text(message) }); },
    /** Only for conditions. */
    answer(value, why) {
      const message = why === undefined || why === null ? null : text(why);
      post({ type: "state", value: value === undefined || value === null ? null : Boolean(value), message });
    },
    on: listen,

    look: () => call("look"),
    icon: (name) => call("icon", { name }),
    storage: Object.freeze({
      get: (key) => storage("get", { key }),
      set: (key, value) => storage("set", { key, value }),
      delete: (key) => storage("delete", { key }),
      keys: () => storage("keys"),
      clear: () => storage("clear"),
    }),

    system: () => call("system"),
    player: Object.freeze({
      get: () => call("player"),
      toggle: () => call("player-do", { do: "toggle" }),
      next: () => call("player-do", { do: "next" }),
      previous: () => call("player-do", { do: "previous" }),
      seek: (to) => call("player-do", { do: "seek", to }),
    }),
    sound: Object.freeze({
      get: () => call("sound"),
      set: (change) => call("set-sound", change),
    }),
    notify: (title, more = "") => call("notify", { title, text: more }),
    open: (address) => call("open", { address: String(address) }),
    run: (program, ...parts) => call("run", { program, arguments: parts.map(String) }),
    runRoutine: (id) => call("command", { name: "routine", id }),
    runAction: (action, settings = {}) => call("run-action", { action, settings }),

    deck: Object.freeze({
      status: () => call("status"),
      list: () => call("decks"),
      pages: () => call("pages"),
      command: (command) => call("command", command),
      openPage: (id) => call("command", { name: "page", id }),
      openProfile: (id) => call("command", { name: "profile", id }),
      nextPage: () => call("command", { name: "next-page" }),
      previousPage: () => call("command", { name: "previous-page" }),
      input: (input) => call("input", input),

      // Only for routines.
      items: () => call("items"),
      look: (spot, look) => call("change-look", { spot, look }),
      clear: (spot) => call("clear-spot", { spot }),
      put: (spot, item) => call("put-item", { spot, item }),
      restore: () => call("restore"),
      keep: () => call("keep"),
      brightness: (value) => call("command", { name: "brightness", value }),
      standby: (is_on) => call("command", { name: "standby", is_on }),
    }),
    profiles: Object.freeze({
      list: () => call("profiles"),
      save: (profile) => call("save-profile", profile),
      delete: (id) => call("delete-profile", { id }),
      settings: () => call("settings"),
      saveSettings: (settings) => call("save-settings", settings),
    }),

    async fetch(address, options = {}) {
      const request = new Request(address, options);
      const body = new Uint8Array(await request.arrayBuffer());
      const answer = await ask({
        type: "fetch",
        address: request.url,
        method: request.method,
        // Request takes some names away that are fine here.
        headers: [...new Headers(options.headers ?? {}), ...request.headers],
        body: toBase64(body),
      });
      const has_body = ![204, 205, 304].includes(answer.status);
      return new Response(has_body ? fromBase64(answer.body) : null, {
        status: answer.status,
        headers: answer.headers,
      });
    },

    plugins: new Proxy(Object.freeze({}), {
      get: (_, id) => (typeof id === "string" ? plugin(id) : undefined),
    }),
  };
  Object.defineProperty(window, "usrdeck", { value: Object.freeze(usrdeck) });

  // Called by usrdeck-web.
  /** The end of the script of a routine, and the line of its error. */
  const end = (error, { file, line } = {}) =>
    post({ type: "ended", error: error === undefined ? null : `${text(error)}${line && file === "script.js" ? `, line ${line}` : ""}` });
  let has_begun = false;
  /** Runs it. An error in how it is written comes to the listener for errors instead. */
  const run = async (script) => {
    if (has_begun || start.place !== "routine") return;
    has_begun = true;
    try {
      await script();
      end();
    } catch (error) {
      report(error);
      end(error ?? "it failed", place(error?.stack));
    }
  };

  Object.defineProperty(window, "__usrdeck", {
    value: (name, event) => {
      if (name === "run") return void run(event);
      if (name === "reply") {
        const asked = waiting.get(event.id);
        if (!asked) return;
        waiting.delete(event.id);
        clearTimeout(asked.timer);
        if ("error" in event) asked.fail(event.error);
        else asked.done(event.ok);
        return;
      }
      if (name === "topic") return tell(event.topic, event.event);
      if (name === "settings") start.settings = event;
      if (name === "size") Object.assign(start, event);
      tell(name, name === "settings" ? usrdeck.settings : event);
    },
  });

  const text = (value) => {
    try {
      if (typeof value === "string") return value;
      return value instanceof Error ? String(value) : (JSON.stringify(value) ?? String(value));
    } catch {
      return String(value);
    }
  };
  // The first line of a stack that is code of the page, as in `run@usrdeck://widget/script.js:3:9`.
  const place = (stack) => {
    const found = /usrdeck:\/\/[^/:\s]+\/([^:\s]*):(\d+):(\d+)/.exec(stack ?? "");
    if (!found) return {};
    const [file, line, column] = [found[1], Number(found[2]), Number(found[3])];
    // Something of usrdeck is before a script of a routine.
    const before = line === 1 && file === "script.js" ? (start.before ?? 0) : 0;
    return { file, line, column: Math.max(1, column - before) };
  };
  const report = (error) =>
    post({ type: "console", level: "error", text: text(error), ...place(error?.stack) });
  for (const [name, level] of [["log", "log"], ["info", "log"], ["debug", "log"], ["warn", "warning"], ["error", "error"]]) {
    const usual = console[name].bind(console);
    console[name] = (...values) => {
      usual(...values);
      post({ type: "console", level, text: values.map(text).join(" "), ...place(new Error().stack) });
    };
  }
  window.addEventListener("error", (event) => {
    // Files that did not load come here too, without a message.
    if (event.message === undefined) return;
    const file = place(`${event.filename}:${event.lineno}:${event.colno}`);
    post({ type: "console", level: "error", text: event.message, ...file });
    if (start.place === "routine" && !has_begun) {
      has_begun = true;
      end(event.message, file);
    }
  });
  window.addEventListener("unhandledrejection", (event) => report(event.reason));
  document.addEventListener("securitypolicyviolation", (event) => {
    post({ type: "console", level: "error", text: `Not allowed, add it to what the widget wants: ${event.blockedURI}` });
  });
})();
