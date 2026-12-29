// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! With a server on this computer. Nothing in here asks another one.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::json;
use usrdeck_core::catalog::{EntryKind, InstallFrom, Question, Warning};

use super::*;

pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const PAGE: &[u8] = b"<p>moon</p>";
const ABOUT: &[u8] = b"name = 'Moon'\nversion = '1.0'\nauthor = 'somebody'\nwants = ['system']";
const PICTURE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 2"><path d="M0 0h2v2z" fill="#f00"/></svg>"##;

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// A list with one widget and one link.
pub fn sample(server: &str) -> Value {
    let file = |path: &str, bytes: &[u8]| json!({"path": format!("plugins/moon/{path}"), "size": bytes.len(), "sha256": sha(bytes)});
    json!({
        "format": 1,
        "note": "a key that nobody knows",
        "homepage": "https://plugins.example/home",
        "commit": COMMIT,
        "date": "2026-12-28T20:15:00Z",
        "files": format!("{server}/{COMMIT}/"),
        "categories": [{"id": "time", "name": "Time"}],
        "plugins": [
            {
                "id": "moon", "name": "Moon", "kind": "html", "author": "somebody",
                "version": "1.0", "description": "The moon.", "category": "time",
                "usrdeck": "1-rw", "license": "MIT", "homepage": null, "source": null,
                "account": null, "tags": ["night"], "platforms": ["linux", "windows"],
                "tested": ["linux", "windows"], "needs": [],
                "permissions": [{"name": "system", "why": "For the light"}],
                "hosts": [], "parts": [], "artwork": [],
                "page": "https://plugins.example/moon", "reviewed": null, "problem": null,
                "preview": file("preview.svg", PICTURE),
                "folder": "moon.usrdeckweb", "base": "plugins/moon/moon.usrdeckweb/",
                "files": [
                    file("moon.usrdeckweb/index.html", PAGE),
                    file("moon.usrdeckweb/img/a b.svg", PICTURE),
                    file("moon.usrdeckweb/widget.toml", ABOUT),
                ],
                "linked": null
            },
            {
                "id": "tool", "name": "Tool", "kind": "compiled", "version": "2",
                "page": "https://plugins.example/tool", "folder": null, "base": null,
                "files": [], "preview": null, "reviewed": null, "problem": null,
                "linked": {"source": "https://plugins.example/tool"}
            }
        ],
        "removed": [{
            "id": "sun", "name": "Sun", "versions": "all", "date": "2026-12-28",
            "why": "broken", "what": "It was too bright.", "todo": "Remove it."
        }]
    })
}

/// The first entry of the sample with other values.
pub fn listed_as(change: &Value) -> Listed {
    let mut value = sample("https://plugins.example");
    for (key, new) in change.as_object().unwrap() {
        value["plugins"][0][key] = new.clone();
    }
    let index = index::read(value, "https://plugins.example/index.json").unwrap();
    index.entries.into_iter().next().unwrap()
}

type Answers = Arc<Mutex<HashMap<String, (String, Vec<u8>)>>>;

struct Server {
    address: String,
    /// The status line with headers, and the body.
    answers: Answers,
    asked: Arc<Mutex<Vec<String>>>,
    is_over: Arc<AtomicBool>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            address: format!("http://{}", listener.local_addr().unwrap()),
            answers: Answers::default(),
            asked: Arc::default(),
            is_over: Arc::default(),
        };
        let (answers, asked) = (server.answers.clone(), server.asked.clone());
        let is_over = server.is_over.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if is_over.load(Ordering::Relaxed) {
                    return;
                }
                let mut stream = stream;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                let _ = reader.read_line(&mut request);
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    request += &line;
                }
                let answer = answers.lock().unwrap().get(&path).cloned();
                asked.lock().unwrap().push(request);
                let (head, body) = answer.unwrap_or(("404 Not Found\r\n".into(), Vec::new()));
                let _ = write!(stream, "HTTP/1.1 {head}Connection: close\r\n\r\n");
                let _ = stream.write_all(&body);
            }
        });
        let all = sample(&server.address);
        server.put("/index.json", all.to_string().as_bytes());
        let base = format!("/{COMMIT}/plugins/moon");
        server.put(&format!("{base}/moon.usrdeckweb/index.html"), PAGE);
        server.put(&format!("{base}/moon.usrdeckweb/img/a%20b.svg"), PICTURE);
        server.put(&format!("{base}/moon.usrdeckweb/widget.toml"), ABOUT);
        server.put(&format!("{base}/preview.svg"), PICTURE);
        server
    }

    fn put(&self, path: &str, body: &[u8]) {
        let head = format!("200 OK\r\nContent-Length: {}\r\n", body.len());
        self.answer(path, &head, body);
    }

    fn answer(&self, path: &str, head: &str, body: &[u8]) {
        let mut answers = self.answers.lock().unwrap();
        answers.insert(path.into(), (head.into(), body.into()));
    }

    fn change(&self, change: impl FnOnce(&mut Value)) {
        let mut all = sample(&self.address);
        change(&mut all);
        self.put("/index.json", all.to_string().as_bytes());
    }

    fn requests(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.address.trim_start_matches("http://"));
    }
}

struct Place {
    folder: tempfile::TempDir,
    server: Server,
}

impl Place {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            server: Server::start(),
        }
    }

    fn open(&self) -> Shop {
        let file = |name: &str| self.folder.path().join(name);
        Shop::open(Paths {
            settings: file("plugin-browser.json"),
            origins: file("plugin-origins.json"),
            data: file("data"),
            list: file("plugin-list.json"),
        })
    }

    /// Switched on, with the list of the server.
    fn shop(&self) -> Shop {
        let shop = self.open();
        let source = format!("{}/index.json", self.server.address);
        shop.set_source(Some(source)).unwrap();
        shop.set_enabled(true).unwrap();
        shop
    }
}

fn origin(shop: &Shop, version: &str, digest: &str) -> Origin {
    Origin {
        kind: EntryKind::Html,
        local: "moon".into(),
        name: "Moon".into(),
        version: version.into(),
        author: "somebody".into(),
        license: Some("MIT".into()),
        source: shop.browser().source,
        commit: COMMIT.into(),
        digest: digest.into(),
        permissions: Vec::new(),
        hosts: Vec::new(),
        hash: String::new(),
    }
}

fn here() -> Here {
    Here {
        plugins: ["moon".into()].into(),
        ..Here::default()
    }
}

const ALL: fn(u64, u64) -> bool = |_, _| true;

#[test]
fn it_is_off_and_asks_nobody() {
    let place = Place::new();
    let shop = place.open();
    let browser = shop.browser();
    assert!(!browser.enabled && !browser.is_custom);
    assert_eq!(browser.source, SOURCE);
    let source = format!("{}/index.json", place.server.address);
    shop.set_source(Some(source.clone())).unwrap();
    let here = here();
    shop.remember("moon", origin(&shop, "1.0", "")).unwrap();
    for error in [
        shop.catalog(true, &here).unwrap_err(),
        shop.preview("moon").unwrap_err(),
        shop.fetch("moon", &ALL).unwrap_err(),
        shop.updates(true, &here).unwrap_err(),
    ] {
        assert_eq!(error, IS_OFF);
    }
    // Turning it on is no request either, and neither is the next start.
    shop.set_enabled(true).unwrap();
    let browser = place.open().browser();
    assert!(browser.enabled && browser.is_custom && browser.source == source);
    assert_eq!(place.server.requests(), 0);
}

#[test]
fn the_list_is_loaded_once() {
    let place = Place::new();
    let shop = place.shop();
    let catalog = shop.catalog(false, &here()).unwrap();
    assert_eq!(catalog.entries.len(), 2);
    assert!(catalog.is_custom && catalog.offline.is_none());
    shop.catalog(false, &here()).unwrap();
    assert_eq!(place.server.requests(), 1);
    shop.catalog(true, &here()).unwrap();
    assert_eq!(place.server.requests(), 2);
    let asked = place.server.asked.lock().unwrap()[0].to_lowercase();
    assert!(asked.contains("user-agent: usrdeck/"), "{asked}");
    for private in ["cookie", "referer", std::env::consts::OS, "x86"] {
        assert!(!asked.contains(private), "{private}: {asked}");
    }
}

#[test]
fn the_files_have_to_be_the_right_ones() {
    let place = Place::new();
    let shop = place.shop();
    let heard = Mutex::new(Vec::new());
    let fetched = shop
        .fetch("moon", &|done, total| {
            heard.lock().unwrap().push((done, total));
            true
        })
        .unwrap();
    assert_eq!(fetched.files.len(), 3);
    assert_eq!(fetched.files[0].bytes, PAGE);
    assert_eq!(fetched.files[1].name, "img/a b.svg");
    let all = (PAGE.len() + PICTURE.len() + ABOUT.len()) as u64;
    assert_eq!(heard.lock().unwrap().last(), Some(&(all, all)));

    let path = format!("/{COMMIT}/plugins/moon/moon.usrdeckweb/index.html");
    let mut other = PAGE.to_vec();
    other[4] = b'M';
    place.server.put(&path, &other);
    let error = shop.fetch("moon", &ALL).unwrap_err();
    assert!(error.contains("not the file"), "{error}");
    place.server.put(&path, &PAGE[1..]);
    assert!(shop.fetch("moon", &ALL).is_err());
    place.server.put(&path, &[PAGE, b"more"].concat());
    let error = shop.fetch("moon", &ALL).unwrap_err();
    assert!(error.contains("larger"), "{error}");
    // Without a length it is noticed later.
    place.server.answer(&path, "200 OK\r\n", &[b'a'; 100_000]);
    let error = shop.fetch("moon", &ALL).unwrap_err();
    assert!(error.contains("larger"), "{error}");
    assert!(shop.fetch("tool", &ALL).unwrap_err().contains("Its page"));
    assert!(shop.fetch("mars", &ALL).unwrap_err().contains("no mars"));
}

#[test]
fn redirects_are_not_followed() {
    let place = Place::new();
    let elsewhere = Place::new();
    let shop = place.shop();
    shop.catalog(false, &here()).unwrap();
    let goal = format!(
        "{}/{COMMIT}/plugins/moon/moon.usrdeckweb/index.html",
        elsewhere.server.address
    );
    place.server.answer(
        &format!("/{COMMIT}/plugins/moon/moon.usrdeckweb/index.html"),
        &format!("302 Found\r\nLocation: {goal}\r\nContent-Length: 0\r\n"),
        b"",
    );
    let error = shop.fetch("moon", &ALL).unwrap_err();
    assert!(error.contains("another address"), "{error}");
    assert_eq!(elsewhere.server.requests(), 0);
}

#[test]
fn it_can_be_stopped() {
    let place = Place::new();
    let shop = place.shop();
    let error = shop.fetch("moon", &|done, _| done == 0).unwrap_err();
    assert!(error.contains("cancelled"), "{error}");
    let count = place.server.requests();
    // Turning the browser off ends it too.
    let error = shop.fetch("moon", &|_, _| {
        let _ = shop.set_enabled(false);
        true
    });
    assert!(error.is_err());
    assert!(place.server.requests() <= count + 1);
    assert_eq!(shop.catalog(false, &here()).unwrap_err(), IS_OFF);
}

#[test]
fn the_last_list_stays_without_a_connection() {
    let place = Place::new();
    place.shop().catalog(false, &here()).unwrap();
    place.server.answer("/index.json", "503 Busy\r\n", b"");
    let shop = place.open();
    let catalog = shop.catalog(false, &here()).unwrap();
    assert_eq!(catalog.entries.len(), 2);
    assert!(catalog.loaded > 0 && catalog.offline.unwrap().contains("503"));
    // A list that cannot be used is no reason to show an old one as if nothing was wrong.
    place.server.change(|value| value["format"] = 9.into());
    let error = shop.catalog(true, &here()).unwrap_err();
    assert!(error.contains("newer usrdeck"), "{error}");
    // And the one of another source is never shown.
    let other = format!("{}/other.json", place.server.address);
    shop.set_source(Some(other)).unwrap();
    assert!(shop.catalog(false, &here()).is_err());
}

#[test]
fn a_huge_list_is_refused() {
    let place = Place::new();
    let shop = place.shop();
    let head = format!("200 OK\r\nContent-Length: {}\r\n", LARGEST_LIST + 1);
    place.server.answer("/index.json", &head, b"{}");
    assert!(shop.catalog(false, &here()).unwrap_err().contains("larger"));
}

#[test]
fn pictures_become_png() {
    let place = Place::new();
    let shop = place.shop();
    let png = shop.preview("moon").unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    let count = place.server.requests();
    shop.preview("moon").unwrap();
    assert_eq!(place.server.requests(), count);
    assert!(shop.preview("tool").is_err());
}

#[test]
fn sources_have_to_be_https() {
    let place = Place::new();
    let shop = place.open();
    for wrong in [
        "http://plugins.example/index.json",
        "plugins.example/index.json",
        "https://plugins.example/",
        "file:///index.json",
        "https://me@plugins.example/index.json",
    ] {
        assert!(shop.set_source(Some(wrong.into())).is_err(), "{wrong}");
    }
    shop.set_source(Some("https://plugins.example/index.json".into()))
        .unwrap();
    assert!(shop.browser().is_custom);
    shop.set_source(Some(SOURCE.into())).unwrap();
    assert!(!shop.browser().is_custom);
}

#[test]
fn a_broken_file_turns_it_off() {
    let place = Place::new();
    let path = place.folder.path().join("plugin-browser.json");
    for text in [
        r#"{"format":1,"enabled":true,"source":"http://plugins.example/a.json"}"#,
        r#"{"format":2,"enabled":true}"#,
        "{",
    ] {
        std::fs::write(&path, text).unwrap();
        assert!(!place.open().browser().enabled, "{text}");
    }
}

#[test]
fn updates_say_what_is_new() {
    let place = Place::new();
    let shop = place.shop();
    let here = here();
    assert!(shop.updates(true, &here).unwrap().is_empty());
    assert_eq!(place.server.requests(), 0, "there is nothing to compare");

    let digest = listed_as(&json!({})).digest;
    shop.remember("moon", origin(&shop, "1.0", &digest))
        .unwrap();
    let only = |shop: &Shop, refresh| shop.updates(refresh, &here).unwrap().remove(0);
    let update = only(&shop, false);
    assert_eq!((update.newer, update.problem), (None, None));
    let entries = shop.catalog(false, &here).unwrap().entries;
    assert_eq!(entries[0].installed.as_deref(), Some("1.0"));
    let gone = shop.catalog(false, &Here::default()).unwrap().entries;
    assert_eq!(gone[0].installed, None);

    place.server.change(|value| {
        value["plugins"][0]["problem"] = json!({"text": "It is broken."});
    });
    assert_eq!(only(&shop, true).problem.unwrap(), "It is broken.");

    place.server.change(|value| {
        let entry = &mut value["plugins"][0];
        entry["version"] = "1.10".into();
        entry["author"] = "somebody-else".into();
        entry["files"][0]["sha256"] = sha(b"else").into();
    });
    let update = only(&shop, true);
    assert_eq!(update.newer.as_deref(), Some("1.10"));
    assert_eq!(update.new_permissions[0].name, "system");
    assert_eq!(update.new_author.as_deref(), Some("somebody-else"));
    shop.remember("moon", origin(&shop, "1.11", &digest))
        .unwrap();
    assert_eq!(only(&shop, false).newer, None);

    place.server.change(|value| {
        value["plugins"] = json!([]);
        value["removed"][0]["id"] = "moon".into();
    });
    let update = only(&shop, true);
    assert!(update.is_gone && update.removed.unwrap().todo == "Remove it.");

    // It is remembered, and nothing is compared with the list of somebody else.
    shop.set_source(None).unwrap();
    let source = format!("{}/index.json?", place.server.address);
    assert!(shop.set_source(Some(source)).is_err());
    let again = place.open();
    assert_eq!(again.origin("moon").unwrap().version, "1.11");
    again.forget("moon").unwrap();
    assert!(place.open().origin("moon").is_none());
}

fn prepare(shop: &Shop) -> Prepared {
    shop.prepare(&InstallFrom::Catalog("moon".into()), &ALL)
        .unwrap()
}

/// Of the widget in the sample, for the first version of it.
pub fn question_and_origin() -> (Question, Origin) {
    let place = Place::new();
    let shop = place.shop();
    let question = prepare(&shop).question;
    (question, origin(&shop, "1.0", ""))
}

/// What the plugin host does.
fn install(shop: &Shop, place: &Place, prepared: Prepared) {
    let Approved::Plugin(package, order) = prepared.approve(true).unwrap() else {
        panic!("it is a plugin");
    };
    let plugins = place.folder.path().join("data/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let folder = plugins.join(package.folder_name());
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::rename(package.folder(), folder).unwrap();
    let installed = shop.installed(order);
    assert!(installed.notes.iter().all(|note| !note.contains("save")));
}

/// A source that is set in a test counts as one of somebody else.
fn other_source(question: &Question) -> Vec<Warning> {
    let source = question.source.clone();
    vec![Warning::OtherSource { source }]
}

#[test]
fn the_question_has_the_facts_and_installs_nothing() {
    let place = Place::new();
    let shop = place.shop();
    let prepared = prepare(&shop);
    let question = &prepared.question;
    assert_eq!((&*question.name, question.files), ("Moon", 3));
    assert_eq!(question.permissions[0].why, "For the light");
    assert!(!question.permissions[0].is_new && question.replaces.is_none());
    assert_eq!(question.commit.as_deref(), Some(COMMIT));
    assert_eq!(question.warnings, other_source(question));
    assert!(question.needs_trust);
    let data = place.folder.path().join("data");
    assert!(!data.join("plugins").exists());
    assert_eq!(data.join("drafts").read_dir().unwrap().count(), 1);
    assert!(prepared.approve(false).is_err());
    assert_eq!(data.join("drafts").read_dir().unwrap().count(), 0);
    assert!(shop.origin("moon").is_none());
}

#[test]
fn the_answer_counts_only_for_the_same_files() {
    let place = Place::new();
    let shop = place.shop();
    let prepared = prepare(&shop);
    let drafts = place.folder.path().join("data/drafts");
    let draft = drafts.read_dir().unwrap().next().unwrap().unwrap().path();
    std::fs::write(draft.join("new/index.html"), "else").unwrap();
    let error = prepared.approve(true).err().unwrap();
    assert!(error.contains("changed"), "{error}");
}

#[test]
fn an_update_says_what_is_different() {
    let place = Place::new();
    let shop = place.shop();
    install(&shop, &place, prepare(&shop));
    assert_eq!(shop.origin("moon").unwrap().permissions, ["system"]);

    // The same again needs no second yes.
    let prepared = prepare(&shop);
    assert!(!prepared.question.needs_trust);
    let old = prepared.question.replaces.as_ref().unwrap();
    assert_eq!(
        (&*old.version, old.license.as_deref()),
        ("1.0", Some("MIT"))
    );
    assert!(prepared.approve(false).is_ok());

    // Somebody else, who wants more.
    let about = b"name = 'Moon'\nversion = '0.9'\nwants = ['system', 'commands']";
    let base = format!("/{COMMIT}/plugins/moon/moon.usrdeckweb");
    place.server.put(&format!("{base}/widget.toml"), about);
    place.server.change(|value| {
        let entry = &mut value["plugins"][0];
        entry["version"] = "0.9".into();
        entry["author"] = "somebody-else".into();
        entry["license"] = "GPL-3.0-only".into();
        entry["files"][2]["size"] = about.len().into();
        entry["files"][2]["sha256"] = sha(about).into();
    });
    shop.catalog(true, &here()).unwrap();
    let page = place
        .folder
        .path()
        .join("data/plugins/moon.usrdeckweb/index.html");
    std::fs::write(page, "mine").unwrap();
    let question = prepare(&shop).question;
    assert!(question.needs_trust);
    let new: Vec<_> = question.permissions.iter().map(|one| one.is_new).collect();
    assert_eq!(new.iter().filter(|is_new| **is_new).count(), 1);
    for warning in [
        Warning::Changed,
        Warning::OtherAuthor {
            old: "somebody".into(),
        },
        Warning::Older {
            installed: "1.0".into(),
        },
    ] {
        assert!(
            question.warnings.contains(&warning),
            "{:?}",
            question.warnings
        );
    }
}

#[test]
fn one_from_elsewhere_is_not_replaced_silently() {
    let place = Place::new();
    let shop = place.shop();
    let folder = place.folder.path().join("data/plugins/moon.usrdeckweb");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("widget.toml"), "name = 'Mine'\nauthor = 'me'").unwrap();
    let question = prepare(&shop).question;
    assert!(question.warnings.contains(&Warning::OtherOrigin));
    let old = "me".into();
    assert!(question.warnings.contains(&Warning::OtherAuthor { old }));
    assert!(question.needs_trust);
}

#[test]
fn files_that_do_not_fit_the_list_are_refused() {
    let place = Place::new();
    let shop = place.shop();
    place
        .server
        .change(|value| value["plugins"][0]["needs"] = json!(["no-such-program"]));
    let question = prepare(&shop).question;
    // The first reason is another one where the browser engine is missing.
    assert!(question.problem.is_some());
    place.server.change(|value| {
        value["plugins"][0]["files"].as_array_mut().unwrap().pop();
    });
    shop.catalog(true, &here()).unwrap();
    let from = InstallFrom::Catalog("moon".into());
    let error = shop.prepare(&from, &ALL).err().unwrap();
    assert!(error.contains("widget.toml"), "{error}");
}

#[test]
fn a_file_needs_no_browser() {
    let place = Place::new();
    let shop = place.open();
    let folder = place.folder.path().join("sun.usrdeckweb");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("widget.toml"), "name = 'S\u{202e}un'").unwrap();
    std::fs::write(folder.join("index.html"), "<p>").unwrap();
    let from = InstallFrom::File(folder.display().to_string());
    let question = shop.prepare(&from, &ALL).unwrap().question;
    assert_eq!((&*question.name, question.kind), ("S un", EntryKind::Html));
    assert_eq!(question.warnings, [Warning::File]);
    assert!(!question.needs_trust && question.commit.is_none());
    let from = InstallFrom::File("sun.usrdeckweb".into());
    assert!(shop.prepare(&from, &ALL).is_err());
    assert_eq!(place.server.requests(), 0);
}

#[test]
fn code_becomes_settings() {
    let place = Place::new();
    let shop = place.shop();
    let base = format!("/{COMMIT}/plugins/clock");
    place.server.put(&format!("{base}/index.html"), PAGE);
    place.server.change(|value| {
        let file = json!({"path": "plugins/clock/index.html", "size": PAGE.len(),
            "sha256": sha(PAGE)});
        let entry = &mut value["plugins"][0];
        entry["id"] = "clock".into();
        entry["kind"] = "custom".into();
        entry["folder"] = "clock".into();
        entry["base"] = "plugins/clock/".into();
        entry["preview"] = Value::Null;
        entry["files"] = json!([file]);
    });
    let from = InstallFrom::Catalog("clock".into());
    let prepared = shop.prepare(&from, &ALL).unwrap();
    let Approved::Code(installed) = prepared.approve(true).unwrap() else {
        panic!("it is code");
    };
    let code = installed.code.unwrap();
    assert_eq!(code["html"], "<p>moon</p>");
    assert_eq!(
        (&code["js"], &code["wants"]),
        (&json!(""), &json!(["system"]))
    );
    assert!(shop.origin("clock").is_none());
}

#[test]
fn an_icon_pack_is_checked_like_one_from_a_file() {
    let place = Place::new();
    let shop = place.shop();
    let base = format!("/{COMMIT}/plugins/shapes/shapes");
    place.server.put(&format!("{base}/triangle.svg"), PICTURE);
    place.server.change(|value| {
        let file = json!({"path": "plugins/shapes/shapes/triangle.svg", "size": PICTURE.len(),
            "sha256": sha(PICTURE)});
        let entry = &mut value["plugins"][0];
        entry["id"] = "shapes".into();
        entry["name"] = "Shapes of a test".into();
        entry["kind"] = "icons".into();
        entry["folder"] = "shapes".into();
        entry["base"] = "plugins/shapes/shapes/".into();
        entry["permissions"] = json!([]);
        entry["preview"] = Value::Null;
        entry["files"] = json!([file]);
    });
    let from = InstallFrom::Catalog("shapes".into());
    let prepared = shop.prepare(&from, &ALL).unwrap();
    assert_eq!(prepared.question.kind, EntryKind::Icons);
    assert!(prepared.question.replaces.is_none());
    let Approved::Icons(ready, order) = prepared.approve(true).unwrap() else {
        panic!("it is a pack");
    };
    assert_eq!(ready.name(), "Shapes of a test");
    assert_eq!(order.installed.id, "shapes");
}

#[test]
fn a_new_version_of_a_program_needs_trust_again() {
    let place = Place::new();
    let shop = place.shop();
    let program = b"#!/bin/sh\n";
    let base = format!("/{COMMIT}/plugins/moon/moon.usrdeck");
    place.server.put(&format!("{base}/run"), program);
    let publish = |version: &str| {
        let about = format!("name = 'Moon'\nversion = '{version}'\ncommand = ['./run']");
        let about = about.as_bytes();
        place.server.put(&format!("{base}/plugin.toml"), about);
        place.server.change(|value| {
            let file = |name: &str, bytes: &[u8]| {
                json!({"path": format!("plugins/moon/moon.usrdeck/{name}"), "size": bytes.len(),
                    "sha256": sha(bytes), "executable": name == "run"})
            };
            let entry = &mut value["plugins"][0];
            entry["version"] = version.into();
            entry["kind"] = "native".into();
            entry["folder"] = "moon.usrdeck".into();
            entry["base"] = "plugins/moon/moon.usrdeck/".into();
            entry["permissions"] = json!([]);
            entry["files"] = json!([file("plugin.toml", about), file("run", program)]);
        });
        shop.catalog(true, &here()).unwrap();
    };
    publish("1.0");
    install(&shop, &place, prepare(&shop));
    publish("1.1");
    let prepared = prepare(&shop);
    let old = prepared.question.replaces.as_ref().unwrap();
    assert_eq!((&*old.version, &*prepared.question.version), ("1.0", "1.1"));
    assert!(prepared.question.reviewed.is_none() && prepared.question.needs_trust);
    assert!(prepared.approve(false).is_err());
}

#[test]
fn it_says_when_nobody_tried_it_on_this_system() {
    let place = Place::new();
    let shop = place.shop();
    let change = |value: &mut Value| value["plugins"][0]["tested"] = json!(["another"]);
    place.server.change(change);
    let question = prepare(&shop).question;
    assert!(question.warnings.contains(&Warning::NotTested));
}
