// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The settings page of a plugin in a real window, with WebKitGTK or WebView2:
//! `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test settings_window -- --ignored`

mod support;

use std::{env, fs};

use serde_json::json;
use support::{Bench, home, until, write};

const MANIFEST: &str = r#"{"Name": "Page", "Version": "1", "CodePath": "nothing",
    "CodePathLin": "run", "CodePathWin": "run.exe", "PropertyInspectorPath": "ui/page.html",
    "Actions": [{"UUID": "com.example.page.a", "Name": "A", "States": [{}]}]}"#;

/// Says in its settings what it reached.
const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><script type="module">
import { name } from "../own.js";
const works = [];
const attempt = async (what, run) => { try { await run(); works.push(what); } catch {} };
const load = (address) => new Promise((done, fail) => {
    const request = new XMLHttpRequest();
    request.onload = () => request.responseText ? done() : fail();
    request.onerror = fail;
    request.open("GET", address);
    request.send();
});
window.fromPopup = new Promise((done) => { window.popupSays = done; });
const all = (async () => {
    await attempt(name, () => load("../own.json"));
    await attempt("outside", () => load("../../secret"));
    await attempt("popup", async () => {
        if (!window.open("popup.html")) throw 1;
        await Promise.race([fromPopup, new Promise((_, fail) => setTimeout(fail, 5000))]);
    });
})();
window.connectElgatoStreamDeckSocket = async (port, uuid, event, info, about) => {
    await all;
    const socket = new WebSocket(`ws://127.0.0.1:${port}`);
    const { action, payload } = JSON.parse(about);
    socket.onopen = () => {
        socket.send(JSON.stringify({ event, uuid }));
        const settings = { ...payload.settings, works };
        socket.send(JSON.stringify({ event: "setSettings", context: uuid, action, payload: settings }));
    };
};
</script>Test page"#;
const POPUP: &str = "<!doctype html><script>opener.popupSays(); close();</script>";

#[test]
#[ignore = "needs a desktop session and usrdeck-web, and opens a window"]
fn a_settings_page_has_the_files_of_its_plugin() {
    let home = home("window");
    let plugins = home.join("data/plugins");
    let folder = plugins.join("com.example.page.sdPlugin");
    write(plugins.join("secret"), "secret");
    write(folder.join("manifest.json"), MANIFEST);
    write(folder.join("own.json"), "{}");
    write(folder.join("own.js"), "export const name = 'own';");
    write(folder.join("ui/page.html"), PAGE);
    write(folder.join("ui/popup.html"), POPUP);
    // It has to be there, and ends at once. The window does not need it.
    let program = folder.join(format!("run{}", env::consts::EXE_SUFFIX));
    fs::copy(env::current_exe().unwrap(), program).unwrap();

    let mut bench = Bench::start(home);
    let action = "com.example.page/com.example.page.a";
    let opened = bench
        .host
        .open_settings_page("item", action, &json!({"a": 1}));
    assert_eq!(opened, Ok(()), "{:?}", bench.host.list());
    let settings = bench.settings("item");
    assert_eq!(settings["a"], 1);
    let works = settings["works"].as_array().unwrap();
    assert!(works.contains(&json!("own")), "{works:?}");
    if cfg!(windows) {
        assert_eq!(works[..], [json!("own"), json!("popup")]);
    }
    for provider in &mut bench.providers {
        provider.stop();
    }
    until("the end", || {
        bench.host.list().iter().all(|plugin| !plugin.running)
    });
}
