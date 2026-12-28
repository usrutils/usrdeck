// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A closed page of the browser engine: it has the files that it was given and the servers that
//! the user allowed, and nothing else.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use serde_json::Value;
use webkit6::glib::{self, Bytes};
use webkit6::prelude::*;
use webkit6::soup::{MessageHeaders, MessageHeadersType};
use webkit6::{
    HardwareAccelerationPolicy, LoadEvent, MemoryPressureSettings, NavigationPolicyDecision,
    NetworkProxyMode, NetworkProxySettings, NetworkSession, PolicyDecisionType, Settings,
    URISchemeRequest, URISchemeResponse, UserContentInjectedFrames, UserContentManager, UserScript,
    UserScriptInjectionTime, WebContext, WebProcessTerminationReason, WebView, gdk, gio,
};

use crate::allowed::MEMORY;
use crate::files::{self, Files, SCHEME, kind, page, rules};
use crate::widget::{End, script};

/// The host of a page that has a process of its own.
const HOST: &str = "widget";

enum Served {
    Files(Files),
    Conditions(Conditions),
}

/// One page. Copies are the same page.
#[derive(Clone)]
pub struct View {
    pub web: WebView,
    host: String,
}

impl View {
    /// The first page of its files.
    pub fn load(&self) {
        self.web.load_uri(&(files::root(&self.host) + "index.html"));
    }

    /// `done` hears when the page did it, also when that went wrong.
    pub fn evaluate(&self, script: &str, done: impl FnOnce(Result<(), String>) + 'static) {
        let cancel = gio::Cancellable::NONE;
        let done = |result: Result<_, glib::Error>| {
            done(result.map(|_| ()).map_err(|error| error.to_string()));
        };
        self.web
            .evaluate_javascript(script, None, None, cancel, done);
    }

    pub fn on_loaded(&self, run: impl Fn() + 'static) {
        self.web.connect_load_changed(move |_, event| {
            if event == LoadEvent::Finished {
                run();
            }
        });
    }

    pub fn on_end(&self, run: impl Fn(End) + 'static) {
        self.web
            .connect_web_process_terminated(move |_, reason| match reason {
                WebProcessTerminationReason::TerminatedByApi => {}
                WebProcessTerminationReason::ExceededMemoryLimit => run(End::Memory),
                _ => run(End::Crash),
            });
    }

    pub fn terminate(&self) {
        self.web.terminate_web_process();
    }
}

/// Conditions that talk to no server share one process, because each process takes much more
/// memory than what runs in it.
pub struct Shared {
    scripts: Conditions,
    room: Room,
}

impl Shared {
    pub fn new() -> Self {
        let scripts = Conditions::default();
        let room = Room::with(Served::Conditions(scripts.clone()), &[]);
        Self { scripts, room }
    }

    pub fn open(&self, js: String, about: &Value, hear: impl Fn(&str) + 'static) -> View {
        let host = self.scripts.add(js);
        let other = self.scripts.any_page();
        let web = self.room.view(about, other.as_ref(), &host, hear);
        self.scripts.allow(&host, &web);
        // Nobody can share a process that is gone.
        let (scripts, ended) = (self.scripts.clone(), host.clone());
        web.connect_web_process_terminated(move |_, _| scripts.forget(&ended));
        View { web, host }
    }
}

/// The scripts of conditions that share a process. Each has a host of its own, which makes them
/// strangers for the browser engine: none can read what belongs to another one.
#[derive(Clone, Default)]
struct Conditions(Rc<RefCell<Scripts>>);

#[derive(Default)]
struct Scripts {
    count: u64,
    /// By host, with the page that may read it.
    all: HashMap<String, (String, glib::WeakRef<WebView>)>,
}

impl Conditions {
    /// Returns the host for `allow`.
    fn add(&self, js: String) -> String {
        let mut scripts = self.0.borrow_mut();
        scripts.all.retain(|_, (_, view)| view.upgrade().is_some());
        scripts.count += 1;
        let host = format!("condition-{}", scripts.count);
        scripts.all.insert(host.clone(), (js, glib::WeakRef::new()));
        host
    }

    fn forget(&self, host: &str) {
        self.0.borrow_mut().all.remove(host);
    }

    /// One that still runs, to share its process.
    fn any_page(&self) -> Option<WebView> {
        let scripts = self.0.borrow();
        let mut pages = scripts.all.values();
        pages.find_map(|(_, view)| view.upgrade())
    }

    /// Only this page gets the script.
    fn allow(&self, host: &str, view: &WebView) {
        if let Some((_, own)) = self.0.borrow_mut().all.get_mut(host) {
            own.set(Some(view));
        }
    }

    fn read(&self, request: &URISchemeRequest) -> Option<(Vec<u8>, &'static str)> {
        let address = request.uri()?;
        let host = address.strip_prefix("usrdeck://")?.split('/').next()?;
        let scripts = self.0.borrow();
        let (js, view) = scripts.all.get(host)?;
        if request.web_view()? != view.upgrade()? {
            return None;
        }
        let text = match request.path()?.as_str() {
            "/index.html" => page(""),
            "/script.js" => js.clone(),
            "/style.css" => String::new(),
            _ => return None,
        };
        let name = request.path()?;
        Some((text.into_bytes(), kind(Path::new(name.as_str()))))
    }
}

/// `rules` is a Content-Security-Policy. The page has it already, but workers only look at the
/// headers of their own file.
fn serve(context: &WebContext, files: Served, rules: String) {
    context.register_uri_scheme(SCHEME, move |request| {
        let path = request.path().unwrap_or_default();
        let found = match &files {
            Served::Conditions(all) => all.read(request),
            Served::Files(files) => files.read(&path),
        };
        let Some((bytes, kind)) = found else {
            return refuse(request, &path);
        };
        let length = bytes.len() as i64;
        let stream = gio::MemoryInputStream::from_bytes(&Bytes::from_owned(bytes));
        let response = URISchemeResponse::new(&stream, length);
        response.set_content_type(kind);
        let headers = MessageHeaders::new(MessageHeadersType::Response);
        headers.append("Content-Security-Policy", &rules);
        response.set_http_headers(headers);
        request.finish_with_response(&response);
    });
    if let Some(security) = context.security_manager() {
        // Lets the page use fetch() for its own files.
        security.register_uri_scheme_as_cors_enabled(SCHEME);
    }
}

fn refuse(request: &URISchemeRequest, path: &str) {
    eprintln!("there is no file {path}");
    let mut error = glib::Error::new(gio::IOErrorEnum::NotFound, "There is no such file");
    request.finish_error(&mut error);
}

/// Pages with the same process, files and rules.
pub struct Room {
    context: WebContext,
    session: NetworkSession,
    rules: String,
}

impl Room {
    pub fn new(files: Files, servers: &[String]) -> Self {
        Self::with(Served::Files(files), servers)
    }

    fn with(files: Served, servers: &[String]) -> Self {
        let mut memory = MemoryPressureSettings::new();
        memory.set_memory_limit(MEMORY as u32);
        // Of the limit. The process ends there.
        memory.set_kill_threshold(1.);
        memory.set_poll_interval(2.);
        let context = WebContext::builder()
            .memory_pressure_settings(&memory)
            .build();
        let rules = rules(servers);
        serve(&context, files, rules.clone());
        let session = NetworkSession::new_ephemeral();
        if servers.is_empty() {
            // The rules refuse everything already. This also stops what they do not cover, such
            // as looking up names ahead of time: there is nothing at port 1.
            let nowhere = NetworkProxySettings::new(Some("socks5://127.0.0.1:1"), &[]);
            session.set_proxy_settings(NetworkProxyMode::Custom, Some(&nowhere));
        }
        session.connect_download_started(|_, download| download.cancel());
        Self {
            context,
            session,
            rules,
        }
    }

    /// `about` is what the script starts with, and `hear` gets the messages of the page. With
    /// `other` it shares the process of that page.
    pub fn open(&self, about: &Value, other: Option<&View>, hear: impl Fn(&str) + 'static) -> View {
        let web = self.view(about, other.map(|other| &other.web), HOST, hear);
        let host = HOST.into();
        View { web, host }
    }

    /// It can only go to addresses of its `host`.
    fn view(
        &self,
        about: &Value,
        other: Option<&WebView>,
        host: &str,
        hear: impl Fn(&str) + 'static,
    ) -> WebView {
        let settings = Settings::new();
        // The pictures are small, and copying them from the graphics card costs more than it saves.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        settings.set_enable_webrtc(false);
        settings.set_enable_page_cache(false);
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        let scripts = UserContentManager::new();
        scripts.add_script(&UserScript::new(
            &script(about),
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        scripts.register_script_message_handler("usrdeck", None);
        scripts.connect_script_message_received(Some("usrdeck"), move |_, value| {
            hear(&value.to_str());
        });
        let builder = WebView::builder()
            .settings(&settings)
            .user_content_manager(&scripts)
            .default_content_security_policy(self.rules.clone());
        let view = match other {
            Some(other) => builder.related_view(other),
            None => builder
                .web_context(&self.context)
                .network_session(&self.session),
        }
        .build();
        // With a transparent one, WebKit leaves out what did not change since the last frame.
        view.set_background_color(&gdk::RGBA::BLACK);
        let root = files::root(host);
        view.connect_decide_policy(move |_, decision, kind| {
            let is_answer = kind == PolicyDecisionType::Response;
            if is_answer || is_own_page(decision.downcast_ref(), &root) {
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
        view
    }
}

fn is_own_page(decision: Option<&NavigationPolicyDecision>, root: &str) -> bool {
    let request = decision
        .and_then(|decision| decision.navigation_action())
        .and_then(|action| action.request());
    let address = request.and_then(|request| request.uri());
    address.is_some_and(|address| address.starts_with(root))
}
