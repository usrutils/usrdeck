// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list with plugins of others, and the question before an installation.

use usrdeck_core::catalog::{
    Asked, AskedHost, Browser, Catalog, Category as Kind, Entry, EntryKind, InstallFrom, Installed,
    Progress, Question, Reason, Replaced, Reviewed, Warning,
};
use usrdeck_core::grant::Permission;

use super::*;

pub(crate) fn browser(enabled: bool) -> Browser {
    Browser {
        enabled,
        source: "https://github.com/usrutils/usrdeck-plugins".into(),
        is_custom: false,
    }
}

fn entry(id: &str, name: &str, kind: EntryKind, category: &str) -> Entry {
    Entry {
        id: id.into(),
        name: name.into(),
        kind,
        author: "Ada Example".into(),
        version: "1.2".into(),
        description: "Shows which lamps are on, and turns them on and off with a key or a dial."
            .into(),
        category: category.into(),
        license: Some("MIT".into()),
        artwork: Vec::new(),
        parts: Vec::new(),
        tags: Vec::new(),
        platforms: vec!["linux".into()],
        tested: vec!["linux".into()],
        usrdeck: "1".into(),
        needs: Vec::new(),
        account: None,
        permissions: Vec::new(),
        hosts: Vec::new(),
        page: Some("https://example.org/page".into()),
        homepage: None,
        source: Some("https://example.org/code".into()),
        has_preview: false,
        files: 4,
        bytes: 12_000,
        reviewed: None,
        problem: None,
        blocked: None,
        installed: None,
    }
}

pub(crate) fn catalog() -> Catalog {
    let category = |id: &str, name: &str| Kind {
        id: id.into(),
        name: name.into(),
    };
    let mut lamps = entry("lamps", "Lamps", EntryKind::Native, "home");
    lamps.needs = vec!["python3".into()];
    lamps.has_preview = true;
    lamps.hosts = vec![Reason {
        name: "lamps.example.org".into(),
        why: "It asks there which lamps you have.".into(),
    }];
    let mut clock = entry("clock", "Word clock", EntryKind::Html, "time");
    clock.permissions = vec![Reason {
        name: "system".into(),
        why: "It is darker when the computer is busy.".into(),
    }];
    clock.reviewed = Some(Reviewed {
        version: "1.2".into(),
        date: "2026-12-20".into(),
    });
    clock.installed = Some("1.1".into());
    let mut old = entry("old", "Old one", EntryKind::Html, "time");
    old.problem = Some("It was changed after it was checked.".into());
    old.blocked = old.problem.clone();
    let mut here = entry("here", "Rain", EntryKind::Custom, "time");
    here.installed = Some("1.2".into());
    let link = entry("link", "Studio", EntryKind::Compiled, "home");
    Catalog {
        source: browser(true).source,
        commit: "0123456789abcdef".into(),
        date: "2026-12-28T12:15:00Z".into(),
        loaded: 1_798_459_200,
        categories: vec![category("home", "Home"), category("time", "Time")],
        entries: vec![lamps, clock, old, here, link],
        ..Catalog::default()
    }
}

pub(crate) fn question() -> Question {
    Question {
        ticket: "t1".into(),
        id: "lamps".into(),
        name: "Lamps".into(),
        kind: EntryKind::Native,
        author: "Ada Example".into(),
        version: "1.2".into(),
        description: "Shows which lamps are on, and turns them on and off.".into(),
        license: Some("MIT".into()),
        artwork: Vec::new(),
        parts: Vec::new(),
        permissions: vec![Asked {
            permission: Permission::System,
            why: "It is darker when the computer is busy.".into(),
            is_new: false,
        }],
        hosts: vec![AskedHost {
            name: "lamps.example.org".into(),
            why: "It asks there which lamps you have.".into(),
            is_new: false,
        }],
        needs: vec!["python3".into()],
        account: None,
        page: None,
        reviewed: None,
        files: 4,
        bytes: 12_000,
        source: browser(true).source,
        commit: Some("0123456789abcdef".into()),
        replaces: None,
        warnings: vec![Warning::Program, Warning::NotReviewed],
        needs_trust: true,
        problem: Some("python3 is not installed.".into()),
    }
}

fn installed(kind: EntryKind, code: Option<serde_json::Value>) -> Installed {
    Installed {
        id: "lamps".into(),
        name: "Lamps".into(),
        version: "1.2".into(),
        kind,
        code,
        notes: vec!["python3 is not installed.".into()],
    }
}

fn open_list(cx: &mut TestAppContext) -> Test<'_> {
    let mut test = open(cx);
    test.cx.simulate_resize(size(px(1180.), px(1600.)));
    test.tell(News::Browser(browser(true)));
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.cx.run_until_parked();
    assert!(!test.calls().iter().any(is_catalog));
    test.click("button Browse…");
    assert!(test.calls().iter().any(is_catalog));
    test.tell(News::Catalog(Ok(Box::new(catalog()))));
    test
}

fn is_catalog(call: &Call) -> bool {
    matches!(call, Call::PluginCatalog { .. })
}

fn is_confirm(call: &Call) -> bool {
    matches!(call, Call::ConfirmInstall { .. })
}

impl Test<'_> {
    fn number(&mut self) -> u64 {
        self.editor.read_with(self.cx, |this, _| this.shelf.number)
    }

    /// Presses the button of an entry and lets the daemon ask.
    fn ask(&mut self, name: &str, question: Question) {
        self.click(name);
        let calls = self.calls();
        let is_prepare = |call: &Call| matches!(call, Call::PrepareInstall { .. });
        assert_eq!(calls.iter().filter(|call| is_prepare(call)).count(), 1);
        assert!(!calls.iter().any(is_confirm));
        let number = self.number();
        self.tell(News::Question(number, Ok(Box::new(question))));
    }
}

#[gpui::test]
fn the_list_is_off_until_somebody_turns_it_on(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.tell(News::Browser(browser(false)));
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.cx.run_until_parked();
    assert!(!test.is_drawn("button Browse…"));
    test.click("plugin browser");
    let calls = test.calls();
    assert!(
        calls
            .iter()
            .any(|call| matches!(call, Call::SetBrowser { enabled: true }))
    );
    assert!(!calls.iter().any(is_catalog));
}

#[gpui::test]
fn entries_are_found_and_opened(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    let previews = test.calls();
    let previews = previews
        .iter()
        .filter(|call| matches!(call, Call::PluginPreview { id } if id == "lamps"));
    assert_eq!(previews.count(), 1);
    // A picture does not move anything.
    let before = test.at("entry here");
    let picture = image::RgbaImage::new(400, 90);
    test.tell(News::Preview("lamps".into(), Some(picture)));
    assert_eq!(test.at("entry here"), before);

    test.click("search plugins");
    test.cx.simulate_input("ada clock");
    assert!(test.is_drawn("entry clock") && !test.is_drawn("entry lamps"));
    test.cx.simulate_input("zzz");
    assert!(test.is_drawn("nothing found"));
    test.editor.update(test.cx, |this, cx| {
        let query = this.shelf.query_for_tests();
        query.update(cx, |query, cx| query.set_text(String::new(), cx));
    });
    test.cx.run_until_parked();

    test.click("entry old");
    assert!(test.is_drawn("entry page") && test.is_drawn("entry problem"));
    // One with a problem cannot be installed.
    test.click("get old");
    assert!(!test.is_drawn("install question"));
    test.click("back to the list");
    test.click("get here");
    assert!(!test.is_drawn("install question"));
    assert!(!test.is_drawn("get link"));
}

#[gpui::test]
fn a_program_is_installed_only_after_a_yes(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    let is_cancel = |call: &Call| matches!(call, Call::CancelInstall { ticket: Some(ticket) } if ticket == "t1");
    // The keyboard starts on Cancel.
    test.ask("get lamps", question());
    test.keys("enter");
    // The click comes when the key is let go.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    test.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    test.cx.run_until_parked();
    assert!(!test.is_drawn("install question"));
    let calls = test.calls();
    assert!(calls.iter().any(is_cancel) && !calls.iter().any(is_confirm));

    test.ask("get lamps", question());
    test.keys("escape");
    assert!(!test.is_drawn("install question"));
    assert!(test.calls().iter().any(is_cancel));

    test.ask("get lamps", question());
    test.click("install");
    assert!(!test.calls().iter().any(is_confirm));
    test.click("trust");
    test.click("install");
    let calls = test.calls();
    assert!(calls.iter().any(
        |call| matches!(call, Call::ConfirmInstall { ticket, trust: true } if ticket == "t1")
    ));
    let number = test.number();
    let done = installed(EntryKind::Native, None);
    test.tell(News::Installed(number, Ok(Box::new(done))));
    assert!(!test.is_drawn("install question") && test.is_drawn("notice"));
    test.click("button Add to the deck");
    test.editor.read_with(test.cx, |this, _| {
        assert_eq!((this.query.as_str(), this.settings_open), ("Lamps", None));
    });
}

#[gpui::test]
fn the_keyboard_stays_in_the_question(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    test.ask("get lamps", question());
    for _ in 0..8 {
        test.keys("tab");
        let is_inside = test.cx.update(|window, cx| {
            let install = test.editor.read(cx).install.as_ref().unwrap();
            install.focus_for_tests().contains_focused(window, cx)
        });
        assert!(is_inside);
    }
    let pages = test.pages();
    test.keys("ctrl-t ctrl-k ctrl-z");
    assert_eq!(test.pages(), pages);
    assert!(test.is_drawn("install question") && !test.is_drawn("quick"));
}

#[gpui::test]
fn loading_can_be_cancelled_and_fail(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    test.click("get lamps");
    let late = test.number();
    test.tell(News::Installing(Progress {
        entry: "lamps".into(),
        done: 5,
        total: 10,
    }));
    test.calls();
    test.click("do not install");
    let stops = |call: &Call| matches!(call, Call::CancelInstall { ticket: None });
    assert!(test.calls().iter().any(stops));
    // An answer that was on its way opens nothing, and its ticket is given back.
    test.tell(News::Question(late, Ok(Box::new(question()))));
    assert!(!test.is_drawn("install question"));
    let gives_back = |call: &Call| matches!(call, Call::CancelInstall { ticket: Some(_) });
    assert!(test.calls().iter().any(gives_back));

    test.click("get lamps");
    let number = test.number();
    test.tell(News::Question(number, Err("The checksum is wrong.".into())));
    assert!(test.is_drawn("install problem") && !test.is_drawn("install"));
    test.click("do not install");
    assert!(!test.is_drawn("install question"));
}

#[gpui::test]
fn an_update_says_what_changes(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    let mut same = question();
    same.kind = EntryKind::Html;
    same.replaces = Some(Replaced {
        version: "1.1".into(),
        author: same.author.clone(),
        license: same.license.clone(),
    });
    same.needs_trust = false;
    assert!(super::super::install::changes(&same).is_empty());
    let mut other = same.clone();
    other.author = "Bob".into();
    other.license = None;
    other.permissions[0].is_new = true;
    other.hosts[0].is_new = true;
    assert_eq!(super::super::install::changes(&other).len(), 4);

    test.ask("get clock", same);
    assert!(test.is_drawn("what changes") && !test.is_drawn("trust"));
    test.click("install");
    assert!(test.calls().iter().any(is_confirm));
}

#[gpui::test]
fn code_of_others_becomes_a_widget(cx: &mut TestAppContext) {
    let mut test = open_list(cx);
    let mut custom = usrdeck_core::action::ActionInfo::clone(&actions()[0]);
    custom.id = "web/custom".into();
    let mut all = actions();
    all.push(custom);
    test.tell(News::Actions(all));
    let mut one = question();
    (one.kind, one.needs_trust) = (EntryKind::Custom, false);
    test.ask("get lamps", one);
    test.click("install");
    let number = test.number();
    let done = installed(EntryKind::Custom, Some(json!({"html": "<p>a</p>"})));
    test.tell(News::Installed(number, Ok(Box::new(done))));
    let before = test.on_keys().len();
    test.click("button Add to the deck");
    assert_eq!(test.on_keys().len(), before + 1);
    let page = test.page();
    let new = page.keys.values().find(|item| item.action == "web/custom");
    assert_eq!(new.unwrap().settings["html"], "<p>a</p>");
}

#[gpui::test]
fn a_file_gets_the_same_question(cx: &mut TestAppContext) {
    let mut test = open(cx);
    test.editor.update(test.cx, |this, cx| {
        this.install_file(std::path::Path::new("/tmp/a.usrdeckplugin"), cx);
    });
    test.cx.run_until_parked();
    let from_file = |call: &Call| matches!(call, Call::PrepareInstall { from: InstallFrom::File(path) } if path == "/tmp/a.usrdeckplugin");
    assert!(test.calls().iter().any(from_file));
    assert!(test.is_drawn("install question"));
    // Without the daemon nothing is left waiting.
    test.tell(News::Offline("usrdeckd stopped.".into()));
    assert!(test.is_drawn("install problem"));
}

/// Loads the real list, and installs the folder in `USRDECK_PLUGIN` with a real daemon.
#[gpui::test]
#[ignore = "needs a simulated deck and the internet, see shots.rs"]
fn a_plugin_is_installed_with_the_daemon(cx: &mut TestAppContext) {
    let path = std::env::var_os("USRDECK_PLUGIN").expect("a plugin is given");
    let mut test = open_with_daemon(cx);
    test.editor.update(test.cx, |this, cx| {
        this.open_settings(Category::Plugins, cx)
    });
    test.settle();
    if !test.is_drawn("button Browse…") {
        test.click("plugin browser");
        test.settle();
    }
    test.click("button Browse…");
    for _ in 0..8 {
        test.settle();
    }
    let list = test
        .editor
        .read_with(test.cx, |this, _| this.shelf.words_for_tests());
    println!("{list}");
    assert!(test.is_drawn("entry moon") && test.is_drawn("get moon"));

    test.editor.update(test.cx, |this, cx| {
        this.install_file(std::path::Path::new(&path), cx);
    });
    test.settle();
    assert!(test.is_drawn("install question") && !test.is_drawn("install problem"));
    println!("before: {}", ask_ctl(&["plugin", "list"]));
    test.click("install");
    test.settle();
    test.settle();
    let notice = test.editor.read_with(test.cx, |this, _| {
        let notice = this.notice.as_ref().expect("it says that it is done");
        (notice.text.to_string(), notice.is_problem)
    });
    println!("{notice:?}");
    assert!(!notice.1);
    println!("after: {}", ask_ctl(&["plugin", "list"]));
    test.click("button Add to the deck");
    test.settle();
    let found = test
        .editor
        .read_with(test.cx, |this, _| (this.query.clone(), this.lines().len()));
    println!("{found:?}");
    assert!(found.1 > 1);
}
