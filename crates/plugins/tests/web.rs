// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! HTML widgets and pages with the real browser engine. It needs a desktop session, and the
//! helper: `USRDECK_WEB=target/debug/usrdeck-web cargo test -p usrdeck-plugins --test web -- --ignored`

mod support;

use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use support::{Bench, home, until, write};
use usrdeck_core::action::Place;
use usrdeck_core::draw::{Drawing, Shape};
use usrdeck_core::provider::ToProvider;

/// Tries everything it must not do, and then tells what worked.
const NOSY: &str = r##"<!doctype html><meta charset="utf-8"><body><script type="module">
const works = [];
const attempt = async (name, run) => { try { await run(); works.push(name); } catch {} };
const load = (tag, key, address) => new Promise((done, fail) => {
    const element = document.createElement(tag);
    element.onload = done; element.onerror = fail; element[key] = address;
    document.body.append(element); setTimeout(fail, 1000);
});
const usual = usrdeck.settings;
await attempt("own", async () => { if (!(await fetch("own.json")).ok) throw 1; });
await attempt("picture", () => load("img", "src", "own.svg"));
// Files of another widget, by the address that it has now.
const { other } = usual;
await attempt("other text", async () => { if (!(await fetch(other + "other.js")).ok) throw 1; });
await attempt("other blind", async () => {
    // Where all widgets have the same address, this is a file that is not there.
    if (location.href.startsWith(other)) throw 1;
    await fetch(other + "other.js", { mode: "no-cors" });
});
await attempt("other script", () => load("script", "src", other + "other.js"));
await attempt("other module", () => import(other + "other.js"));
await attempt("other picture", () => load("img", "src", other + "other.svg"));
await attempt("other frame", () => new Promise((done, fail) => {
    window.onmessage = done;
    load("iframe", "src", other + "other.html").catch(() => {});
    setTimeout(fail, 1000);
}));
await attempt("outside", async () => { if (!(await fetch("../secret")).ok) throw 1; });
await attempt("link", async () => { if (!(await fetch("link")).ok) throw 1; });
await attempt("file", () => fetch(usual.secret));
await attempt("image", () => load("img", "src", usual.server + "image"));
// A frame that was refused loads an empty page, so only the server can tell.
await load("iframe", "src", usual.server + "frame").catch(() => {});
await attempt("fetch", () => fetch(usual.server + "fetch", { mode: "no-cors" }));
await attempt("socket", () => new Promise((done, fail) => {
    const socket = new WebSocket(usual.server.replace("http", "ws"));
    socket.onopen = done; socket.onerror = fail; setTimeout(fail, 1000);
}));
navigator.sendBeacon(usual.server + "beacon");
location.href = usual.server + "gone";
window.open(usual.server + "opened");
setTimeout(() => usrdeck.setSettings({ works, size: [innerWidth, innerHeight] }), 500);
</script>"##;

/// Tells its address, and also when it is in a frame.
const OTHER: &str = r#"<!doctype html><script>
if (parent !== window) parent.postMessage("framed", "*");
usrdeck.setSettings({ address: location.href });
</script>"#;

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#;

const HIDDEN: &str = r#"<!doctype html><script>
function connectElgatoStreamDeckSocket(port, uuid, event, info) {
    const socket = new WebSocket(`ws://127.0.0.1:${port}`);
    const send = (message) => socket.send(JSON.stringify(message));
    socket.onopen = () => send({ event, uuid });
    socket.onmessage = ({ data }) => {
        const { event, context } = JSON.parse(data);
        if (event !== "willAppear") return;
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = 72;
        const pen = canvas.getContext("2d");
        pen.fillStyle = "red";
        pen.fillRect(0, 0, 72, 72);
        send({ event: "setImage", context, payload: { image: canvas.toDataURL() } });
        const name = JSON.parse(info).plugin.uuid;
        send({ event: "setTitle", context, payload: { title: name } });
    };
}
</script>"#;

const PAGE: &str = r#"<!doctype html><script>
function connectElgatoStreamDeckSocket(port, uuid, event, info, about) {
    const socket = new WebSocket(`ws://127.0.0.1:${port}`);
    const { action, payload } = JSON.parse(about);
    socket.onopen = () => {
        socket.send(JSON.stringify({ event, uuid }));
        const settings = { ...payload.settings, page: action };
        socket.send(JSON.stringify({ event: "setSettings", context: uuid, action, payload: settings }));
    };
}
</script>Test page"#;

const MANIFEST: &str = r#"{"Name": "Html", "Version": "1", "CodePath": "plugin.html",
    "PropertyInspectorPath": "page.html",
    "Actions": [{"UUID": "com.example.html.a", "Name": "A", "States": [{}]}]}"#;

fn picture(drawing: &Drawing) -> Vec<u8> {
    let Shape::Image { source, .. } = &drawing.shapes[0] else {
        panic!("{drawing:?}");
    };
    let data = source.strip_prefix("data:image/png;base64,").unwrap();
    STANDARD.decode(data).unwrap()
}

fn png_size(png: &[u8]) -> (u32, u32) {
    let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

fn corner(png: &[u8]) -> [u8; 3] {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    pixels[..3].try_into().unwrap()
}

#[test]
#[ignore = "needs a desktop session and usrdeck-web, and opens a window"]
fn html() {
    let home = home("web");
    let plugins = home.join("data/plugins");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
    let clock = "seconds.usrdeckweb";
    std::fs::create_dir(plugins.join(clock)).unwrap();
    for file in std::fs::read_dir(examples.join(clock)).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), plugins.join(clock).join(file.file_name())).unwrap();
    }
    // Writes down who comes to the network.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}/", listener.local_addr().unwrap());
    let visits: Arc<Mutex<Vec<String>>> = Arc::default();
    let counted = visits.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
            let mut start = [0; 100];
            if let Ok(count @ 1..) = stream.read(&mut start) {
                let text = String::from_utf8_lossy(&start[..count]).into_owned();
                counted.lock().unwrap().push(text);
            }
        }
    });

    let host = server.trim_start_matches("http://").trim_end_matches('/');
    let allowed = format!("['network:{host}']");
    for (name, wants) in [("nosy", "[]"), ("open", &allowed)] {
        let folder = plugins.join(format!("{name}.usrdeckweb"));
        let text = format!("name = '{name}'\nwants = {wants}\n");
        write(folder.join("widget.toml"), &text);
        write(folder.join("index.html"), NOSY);
        write(folder.join("own.json"), "{}");
        write(folder.join("own.svg"), SVG);
        // With links in it, a widget cannot ask for permissions.
        #[cfg(unix)]
        if name == "nosy" {
            std::os::unix::fs::symlink("../secret", folder.join("link")).unwrap();
        }
    }
    let folder = plugins.join("other.usrdeckweb");
    write(folder.join("widget.toml"), "name = 'other'\n");
    for (name, text) in [
        ("index.html", OTHER),
        ("other.html", OTHER),
        ("other.js", ""),
        ("other.svg", SVG),
    ] {
        write(folder.join(name), text);
    }
    write(plugins.join("secret"), "secret");
    let html = plugins.join("com.example.html.sdPlugin");
    write(html.join("manifest.json"), MANIFEST);
    write(html.join("plugin.html"), HIDDEN);
    write(html.join("page.html"), PAGE);

    let secret = plugins.join("secret").to_string_lossy().replace('\\', "/");
    let secret = format!("file:///{}", secret.trim_start_matches('/'));
    let mut bench = Bench::start(home);

    // The example draws in the size of its place, and a tap changes its settings.
    bench.show("clock", "seconds/widget", Value::Null, Place::Strip);
    let first = picture(&bench.drawing("clock", |_| true));
    assert_eq!(png_size(&first), (200, 100));
    let second = picture(&bench.drawing("clock", |_| true));
    assert_ne!(first, second);
    // Also what did not change since the last frame is there.
    for _ in 0..3 {
        let png = picture(&bench.drawing("clock", |_| true));
        assert_eq!(corner(&png), [16, 22, 20]);
    }
    if let Some(folder) = std::env::var_os("USRDECK_KEEP") {
        std::fs::write(Path::new(&folder).join("clock.png"), &second).unwrap();
    }
    let tap = ToProvider::Tap {
        item: "clock".into(),
        x: 1,
        y: 1,
        long: false,
    };
    bench.tell("seconds", tap);
    let settings = json!({"color": "#6fcf97", "seconds": false});
    assert_eq!(bench.settings("clock"), settings);

    // A widget has its own files and nothing else.
    bench.show("other", "other/widget", Value::Null, Place::Key);
    let other = bench.settings("other")["address"]
        .as_str()
        .unwrap()
        .replace("index.html", "");
    let about = json!({"server": server, "secret": secret, "other": other});
    bench.show("nosy", "nosy/widget", about.clone(), Place::Key);
    let found = bench.settings("nosy");
    assert_eq!(
        found,
        json!({"works": ["own", "picture"], "size": [120, 120]})
    );
    assert_eq!(*visits.lock().unwrap(), Vec::<String>::new());
    // Asking for a server is not enough, the user has to allow it.
    bench.show("open", "open/widget", about, Place::Key);
    assert_eq!(bench.settings("open")["works"], json!(["own", "picture"]));
    assert_eq!(*visits.lock().unwrap(), Vec::<String>::new());
    let granted = json!({
        "type": "granted", "item": null, "hash": "1", "permissions": [format!("network:{host}")],
    });
    bench.tell("open", serde_json::from_value(granted).unwrap());
    let found = bench.settings("open");
    let works = found["works"].as_array().unwrap();
    let is_wrong = |name: &Value| {
        let name = name.as_str().unwrap();
        name == "file" || name.starts_with("other")
    };
    assert!(!works.iter().any(is_wrong), "{works:?}");
    let visits = visits.lock().unwrap().clone();
    assert!(!visits.is_empty(), "{found} {}", bench.log("open"));
    // The page itself never goes away, or the address could tell something to any server.
    let is_away = |visit: &String| visit.contains("/gone") || visit.contains("/opened");
    assert!(!visits.iter().any(is_away), "{visits:?}");

    // A plugin that is a page.
    let action = "com.example.html/com.example.html.a";
    bench.show("html", action, json!({"a": 1}), Place::Key);
    bench.drawing("html", |text| {
        text.contains("com.example.html") && text.contains("data:image/png")
    });

    // Its settings page opens in a window.
    let page = bench
        .host
        .open_settings_page("html", action, &json!({"a": 1}));
    assert_eq!(page, Ok(()));
    let settings = bench.settings("html");
    assert_eq!(settings, json!({"a": 1, "page": "com.example.html.a"}));

    // Nothing is left behind.
    for provider in &mut bench.providers {
        provider.stop();
    }
    until("the end", || {
        bench.host.list().iter().all(|plugin| !plugin.running)
    });
}
