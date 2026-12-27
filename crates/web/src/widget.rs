// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! HTML widgets: one page for each item, drawn offscreen and sent when it changed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use usrdeck_core::provider::ToProvider;
use webkit6::prelude::*;
use webkit6::{
    HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision, NetworkProxyMode,
    NetworkProxySettings, NetworkSession, PolicyDecisionType, Settings, UserContentInjectedFrames,
    UserContentManager, UserScript, UserScriptInjectionTime, WebContext, WebView, gdk, glib,
};

use crate::files;
use crate::frame::Frames;
use crate::offscreen::Offscreen;
use crate::{WidgetStart, say};

const SCRIPT: &str = include_str!("widget.js");
/// A page that did not change for this long is looked at less often.
const CALM: Duration = Duration::from_secs(1);
const LOOK_WHEN_CALM: Duration = Duration::from_millis(100);
/// A hidden page stays open, because people go back and forth between pages of the deck.
const KEEP: Duration = Duration::from_secs(60);
/// Events for a page that is still loading.
const MAX_EARLY: usize = 100;

pub struct Widgets {
    start: WidgetStart,
    context: WebContext,
    session: NetworkSession,
    items: HashMap<String, Rc<RefCell<Item>>>,
}

struct Item {
    id: String,
    page: Offscreen,
    frames: Frames,
    is_shown: bool,
    /// On a dial there is nothing to see.
    is_visible: bool,
    is_loaded: bool,
    /// Scripts that wait for the page.
    early: Vec<String>,
    /// The time between two frames.
    pause: Duration,
    last_change: Instant,
    timer: Option<glib::SourceId>,
}

impl Widgets {
    pub fn new(start: WidgetStart) -> Self {
        let context = WebContext::new();
        files::serve(&context, &start.folder);
        let session = NetworkSession::new_ephemeral();
        if start.network.is_empty() {
            // The rules below refuse everything already. This also stops what they do not cover,
            // such as looking up names ahead of time: there is nothing at port 1.
            let nowhere = NetworkProxySettings::new(Some("socks5://127.0.0.1:1"), &[]);
            session.set_proxy_settings(NetworkProxyMode::Custom, Some(&nowhere));
        }
        session.connect_download_started(|_, download| download.cancel());
        // The size of a widget is in pixels of the deck, whatever the desktop uses.
        if let Some(settings) = webkit6::gtk::Settings::default() {
            settings.set_gtk_xft_dpi(96 * 1024);
        }
        Self {
            start,
            context,
            session,
            items: HashMap::new(),
        }
    }

    pub fn tell(&mut self, message: ToProvider) {
        match message {
            ToProvider::Show {
                item,
                settings,
                place,
                width,
                height,
                ..
            } => {
                let settings = self.with_defaults(settings);
                let is_visible = width > 0 && height > 0;
                if let Some(known) = self.items.get(&item) {
                    let mut open = known.borrow_mut();
                    open.page.resize(width, height);
                    open.is_visible = is_visible;
                    open.run("size", &json!({"width": width, "height": height}));
                    open.run("settings", &settings);
                    open.show(true);
                    drop(open);
                    look_again(known);
                    return;
                }
                let about = json!({
                    "place": place,
                    "width": width,
                    "height": height,
                    "settings": settings,
                });
                let page = Offscreen::new(self.view(&item, &about), width, height);
                let known = Rc::new(RefCell::new(Item {
                    id: item.clone(),
                    page,
                    frames: Frames::default(),
                    is_shown: true,
                    is_visible,
                    is_loaded: false,
                    early: Vec::new(),
                    pause: Duration::from_secs(1) / self.start.frames_per_second.clamp(1, 60),
                    last_change: Instant::now(),
                    timer: None,
                }));
                follow_loading(&known);
                known.borrow().page.view.load_uri(files::START);
                self.items.insert(item, known);
            }
            ToProvider::Hide { item } => {
                if let Some(known) = self.items.get(&item) {
                    known.borrow_mut().show(false);
                }
            }
            ToProvider::Settings { item, settings } => {
                let settings = self.with_defaults(settings);
                self.event(&item, "settings", &settings);
            }
            ToProvider::KeyDown { item } => self.event(&item, "keydown", &json!({})),
            ToProvider::KeyUp { item } => self.event(&item, "keyup", &json!({})),
            ToProvider::DialTurn {
                item,
                dial,
                steps,
                pressed,
            } => {
                let event = json!({"dial": dial, "steps": steps, "pressed": pressed});
                self.event(&item, "turn", &event);
            }
            ToProvider::DialDown { item, dial } => {
                self.event(&item, "dialdown", &json!({"dial": dial}));
            }
            ToProvider::DialUp { item, dial } => {
                self.event(&item, "dialup", &json!({"dial": dial}));
            }
            ToProvider::Tap { item, x, y, long } => {
                self.event(&item, "tap", &json!({"x": x, "y": y, "long": long}));
            }
            ToProvider::Swipe { item, from, to } => {
                let place = |(x, y): (u32, u32)| json!({"x": x, "y": y});
                let event = json!({"from": place(from), "to": place(to)});
                self.event(&item, "swipe", &event);
            }
            ToProvider::Page { .. } | ToProvider::Units(_) => {}
        }
        self.close_old();
    }

    fn event(&self, item: &str, name: &str, event: &Value) {
        if let Some(known) = self.items.get(item) {
            known.borrow_mut().run(name, event);
            look_again(known);
        }
    }

    fn with_defaults(&self, settings: Value) -> Value {
        let mut all: Map<String, Value> = self.start.defaults.clone();
        if let Value::Object(settings) = settings {
            all.extend(settings);
        }
        Value::Object(all)
    }

    /// Closes pages that were hidden long ago. Hiding something else is a good time for it.
    fn close_old(&mut self) {
        self.items.retain(|_, item| {
            let item = item.borrow();
            item.is_shown || item.last_change.elapsed() < KEEP
        });
    }

    fn view(&self, id: &str, about: &Value) -> WebView {
        let settings = Settings::new();
        // The pictures are small, and copying them from the graphics card costs more than it saves.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        settings.set_enable_webrtc(false);
        settings.set_enable_page_cache(false);
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        let scripts = UserContentManager::new();
        scripts.add_script(&UserScript::new(
            &SCRIPT.replacen("START;", &format!("{about};"), 1),
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        scripts.register_script_message_handler("usrdeck", None);
        let item = id.to_owned();
        scripts.connect_script_message_received(Some("usrdeck"), move |_, value| {
            receive(&item, &value.to_str());
        });
        let builder = WebView::builder()
            .settings(&settings)
            .user_content_manager(&scripts)
            .default_content_security_policy(rules(&self.start.network));
        // Items of one widget share a process.
        let view = match self.items.values().next() {
            Some(other) => builder.related_view(&other.borrow().page.view),
            None => builder
                .web_context(&self.context)
                .network_session(&self.session),
        }
        .build();
        // With a transparent one, WebKit leaves out what did not change since the last frame.
        view.set_background_color(&gdk::RGBA::BLACK);
        view.connect_decide_policy(|_, decision, kind| {
            let is_answer = kind == PolicyDecisionType::Response;
            if is_answer || is_own_page(decision.downcast_ref()) {
                return false;
            }
            decision.ignore();
            true
        });
        view.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        // alert() and the like would open a window.
        view.connect_script_dialog(|_, _| true);
        view.connect_web_process_terminated(|_, _| {
            // The plugin host starts all of it again.
            eprintln!("the page crashed");
            std::process::exit(1);
        });
        view
    }
}

fn is_own_page(decision: Option<&NavigationPolicyDecision>) -> bool {
    let request = decision
        .and_then(|decision| decision.navigation_action())
        .and_then(|action| action.request());
    let address = request.and_then(|request| request.uri());
    address.is_some_and(|address| address.starts_with(files::ROOT))
}

/// What the page may load, as a Content-Security-Policy.
fn rules(servers: &[String]) -> String {
    let mut from = String::from("usrdeck: data: blob:");
    for server in servers {
        // Without a port, a rule means only the usual one.
        let server = if server == "*" { "*:*" } else { server };
        for scheme in ["https", "http", "wss", "ws"] {
            from += &format!(" {scheme}://{server}");
        }
    }
    format!(
        "default-src 'unsafe-inline' 'unsafe-eval' {from}; \
         frame-src 'none'; object-src 'none'; form-action 'none'"
    )
}

/// A message of the script in the page.
fn receive(item: &str, text: &str) {
    let Ok(Value::Object(mut message)) = serde_json::from_str::<Value>(text) else {
        return;
    };
    match message.get("type").and_then(Value::as_str) {
        Some("log") => {
            let text = message.get("message").and_then(Value::as_str);
            eprintln!("{item}: {}", text.unwrap_or_default());
        }
        Some("settings" | "done" | "failed") => {
            message.insert("item".into(), item.into());
            say(&Value::Object(message));
        }
        _ => {}
    }
}

fn follow_loading(item: &Rc<RefCell<Item>>) {
    let weak = Rc::downgrade(item);
    let view = item.borrow().page.view.clone();
    view.connect_load_changed(move |_, event| {
        let Some(item) = weak.upgrade() else {
            return;
        };
        if event == LoadEvent::Finished {
            let mut open = item.borrow_mut();
            open.is_loaded = true;
            for script in std::mem::take(&mut open.early) {
                open.evaluate(&script);
            }
            drop(open);
            look_again(&item);
        }
    });
}

/// Looks for a new frame soon, and goes on with it.
fn look_again(item: &Rc<RefCell<Item>>) {
    let mut open = item.borrow_mut();
    open.last_change = Instant::now();
    if let Some(timer) = open.timer.take() {
        timer.remove();
    }
    plan(item, &mut open);
}

fn plan(item: &Rc<RefCell<Item>>, open: &mut Item) {
    if !open.is_shown || !open.is_visible || !open.is_loaded {
        return;
    }
    let is_calm = open.last_change.elapsed() > CALM;
    let pause = if is_calm {
        open.pause.max(LOOK_WHEN_CALM)
    } else {
        open.pause
    };
    let weak = Rc::downgrade(item);
    open.timer = Some(glib::timeout_add_local_once(pause, move || {
        let Some(item) = weak.upgrade() else {
            return;
        };
        let mut open = item.borrow_mut();
        open.timer = None;
        open.send_frame();
        plan(&item, &mut open);
    }));
}

impl Item {
    fn run(&mut self, name: &str, event: &Value) {
        let script = format!("__usrdeck({name:?}, {event})");
        if self.is_loaded {
            self.evaluate(&script);
        } else if self.early.len() < MAX_EARLY {
            self.early.push(script);
        }
    }

    fn evaluate(&self, script: &str) {
        let done = |result: Result<_, glib::Error>| {
            if let Err(error) = result {
                eprintln!("{error}");
            }
        };
        let view = &self.page.view;
        view.evaluate_javascript(script, None, None, webkit6::gio::Cancellable::NONE, done);
    }

    fn show(&mut self, is_shown: bool) {
        self.is_shown = is_shown;
        self.page.show(is_shown);
        self.last_change = Instant::now();
        if is_shown {
            self.frames.forget();
        } else if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn send_frame(&mut self) {
        let texture = self.page.picture();
        let Some(source) = texture.and_then(|texture| self.frames.next(texture)) else {
            return;
        };
        self.last_change = Instant::now();
        let (width, height) = self.page.size();
        say(&json!({
            "type": "draw",
            "item": self.id,
            "drawing": {"shapes": [{
                "type": "image",
                "area": {"x": 0, "y": 0, "width": width, "height": height},
                "source": source,
            }]},
        }));
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_is_closed_unless_somebody_asks() {
        assert!(!rules(&[]).contains("http"));
        let some = rules(&["example.org".into()]);
        assert!(some.contains(" https://example.org "));
        assert!(!some.contains('*'));
    }

    #[test]
    fn the_script_gets_its_start() {
        assert_eq!(SCRIPT.matches("START;").count(), 1);
    }
}
