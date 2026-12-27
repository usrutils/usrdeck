// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

// The `usrdeck` object of a widget. START is replaced with what the item is like at first.
(() => {
  const start = START;
  const listeners = new Map();
  const post = (message) =>
    window.webkit.messageHandlers.usrdeck.postMessage(JSON.stringify(message));
  const text = (value) => {
    try {
      return typeof value === "string" ? value : value?.stack ? `${value}\n${value.stack}` : JSON.stringify(value);
    } catch {
      return String(value);
    }
  };

  const usrdeck = {
    /** "key", "dial" or "strip" */
    get place() { return start.place; },
    get width() { return start.width; },
    get height() { return start.height; },
    get settings() { return structuredClone(start.settings); },
    /** Replaces the settings. They are saved in the profile. */
    setSettings(settings) {
      start.settings = JSON.parse(JSON.stringify(settings));
      post({ type: "settings", settings: start.settings });
    },
    /** Shows for a moment that something worked, or that it did not. */
    done() { post({ type: "done" }); },
    fail(message) { post({ type: "failed", message: text(message) }); },
    /** Calls `run` for each event with this name. */
    on(name, run) {
      if (!listeners.has(name)) listeners.set(name, []);
      listeners.get(name).push(run);
    },
  };
  Object.defineProperty(window, "usrdeck", { value: Object.freeze(usrdeck) });

  // Called by usrdeck-web.
  Object.defineProperty(window, "__usrdeck", {
    value: (name, event) => {
      if (name === "settings") start.settings = event;
      if (name === "size") Object.assign(start, event);
      for (const run of listeners.get(name) ?? []) {
        try {
          run(name === "settings" ? usrdeck.settings : event);
        } catch (error) {
          console.error(error);
        }
      }
    },
  });

  for (const level of ["log", "info", "warn", "error"]) {
    const usual = console[level].bind(console);
    console[level] = (...values) => {
      usual(...values);
      post({ type: "log", message: values.map(text).join(" ") });
    };
  }
  window.addEventListener("error", (event) => {
    post({ type: "log", message: `${event.message} (${event.filename}:${event.lineno})` });
  });
  window.addEventListener("unhandledrejection", (event) => {
    post({ type: "log", message: `unhandled: ${text(event.reason)}` });
  });
  document.addEventListener("securitypolicyviolation", (event) => {
    post({ type: "log", message: `not allowed by widget.toml: ${event.blockedURI}` });
  });
})();
