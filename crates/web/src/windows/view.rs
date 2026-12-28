// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages with code that nobody checked: widgets, and conditions in JavaScript. A page has its own
//! files, the servers that the user allowed, and nothing else.
//!
//! WebView2 only makes pages in windows, so each has one that is far outside of all screens.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ::windows::Win32::Foundation::E_POINTER;
use ::windows::Win32::UI::Shell::SHCreateMemStream;
use ::windows::core::{HSTRING, Interface, Result, w};
use serde_json::{Value, json};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};

use super::engine::{self, Kind, text};
use super::main_thread::{self, Timer};
use super::memory;
use super::window::Hidden;
use crate::allowed::is_server;
use crate::files::{self, Files, SCHEME, rules};
use crate::widget::{End, script};

/// How long the engine may take to end a page that hangs.
const PATIENCE: Duration = Duration::from_secs(1);

/// Pages with the same files and rules.
pub struct Room(Rc<Rules>);

struct Rules {
    files: Files,
    servers: Vec<String>,
    /// Another one for each room, also in other processes, because all of them share an engine.
    host: String,
    policy: String,
}

impl Room {
    pub fn new(files: Files, servers: &[String]) -> Self {
        Self(Rc::new(Rules {
            files,
            servers: servers.into(),
            host: new_host(),
            // Connections between browsers do not count as one to a server.
            policy: rules(servers) + "; webrtc 'block'",
        }))
    }

    /// `about` is what the script starts with, and `hear` gets the messages of the page. The engine
    /// decides which pages share a process.
    pub fn open(&self, about: &Value, _: Option<&View>, hear: impl Fn(&str) + 'static) -> View {
        View::open(&self.0, script(about), Rc::new(hear))
    }
}

fn new_host() -> String {
    thread_local!(static COUNT: Cell<u64> = const { Cell::new(0) });
    let count = COUNT.get() + 1;
    COUNT.set(count);
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or_default().as_micros();
    format!("page-{}-{now:x}-{count}", std::process::id())
}

/// Conditions without servers. Here they have nothing in common: the engine never puts pages with
/// different hosts into one process.
pub struct Shared;

impl Shared {
    pub fn new() -> Self {
        Self
    }

    pub fn open(&self, js: String, about: &Value, hear: impl Fn(&str) + 'static) -> View {
        let (html, css) = (String::new(), String::new());
        Room::new(Files::Code { html, css, js }, &[]).open(about, None, hear)
    }
}

thread_local! {
    static ALL: RefCell<Vec<Weak<Page>>> = const { RefCell::new(Vec::new()) };
}

/// Whether there is any page of this kind.
pub fn has_pages(kind: Kind) -> bool {
    ALL.with_borrow(|all| {
        let mut all = all.iter().filter_map(Weak::upgrade);
        all.any(|page| page.kind == kind)
    })
}

/// Ends the pages with these addresses, because they took too much memory.
pub fn end_for_memory(addresses: &[String]) {
    let all: Vec<_> = ALL.with_borrow(|all| all.iter().filter_map(Weak::upgrade).collect());
    for page in all {
        let root = files::root(&page.rules.host);
        if !page.is_over.get() && addresses.iter().any(|own| own.starts_with(&root)) {
            page.end(End::Memory);
            View(page).terminate();
        }
    }
}

type Hear = Rc<dyn Fn(&str)>;
type OnEnd = Rc<dyn Fn(End)>;

/// One page. Copies are the same page.
#[derive(Clone)]
pub struct View(Rc<Page>);

struct Page {
    kind: Kind,
    rules: Rc<Rules>,
    window: Hidden,
    /// Not before the engine made it, and not after its end.
    parts: RefCell<Option<Parts>>,
    /// `load` came before the page was there.
    is_wanted: Cell<bool>,
    is_ready: Cell<bool>,
    is_over: Cell<bool>,
    is_visible: Cell<bool>,
    on_loaded: RefCell<Option<Rc<dyn Fn()>>>,
    on_end: RefCell<Option<OnEnd>>,
}

#[derive(Clone)]
struct Parts {
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some(parts) = self.parts.take() {
            // SAFETY: the page belongs to this thread, and nobody uses it any more.
            let _ = unsafe { parts.controller.Close() };
        }
    }
}

impl View {
    fn open(rules: &Rc<Rules>, script: String, hear: Hear) -> Self {
        let window = Hidden::open().unwrap_or_else(|error| {
            eprintln!("there is no window for a page: {error}");
            main_thread::leave(1);
        });
        let page = Rc::new(Page {
            kind: if rules.servers.is_empty() {
                Kind::Closed
            } else {
                Kind::Open
            },
            rules: rules.clone(),
            window,
            parts: RefCell::default(),
            is_wanted: Cell::default(),
            is_ready: Cell::default(),
            is_over: Cell::default(),
            is_visible: Cell::new(true),
            on_loaded: RefCell::default(),
            on_end: RefCell::default(),
        });
        ALL.with_borrow_mut(|all| {
            all.retain(|page| page.strong_count() > 0);
            all.push(Rc::downgrade(&page));
        });
        let kind = page.kind;
        let weak = Rc::downgrade(&page);
        engine::with(kind, move |environment| {
            let Some(page) = weak.upgrade() else {
                return;
            };
            memory::watch(kind, environment);
            let engine = environment.clone();
            let window = page.window.0;
            engine::new_page(environment, window, move |result| {
                let result = result.and_then(|controller| {
                    let Some(page) = weak.upgrade() else {
                        // SAFETY: nobody else knows it.
                        return unsafe { controller.Close() };
                    };
                    page.start(&engine, controller, &script, hear)
                });
                // Without its page, nobody waits for this.
                if let (Err(error), Some(page)) = (result, weak.upgrade()) {
                    eprintln!("a page does not open: {error}");
                    page.end(End::Crash);
                }
            });
        });
        Self(page)
    }

    /// The first page of its files.
    pub fn load(&self) {
        self.0.is_wanted.set(true);
        if self.0.is_ready.get() {
            self.0.load();
        }
    }

    /// `done` hears when the page did it, also when that went wrong. A page that is still starting
    /// did it at once.
    pub fn evaluate(
        &self,
        script: &str,
        done: impl FnOnce(std::result::Result<(), String>) + 'static,
    ) {
        let Some(parts) = self.0.parts() else {
            return done(Ok(()));
        };
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, _| {
            done(result.map_err(|error| error.to_string()));
            Ok(())
        }));
        // SAFETY: the script lives longer than the call.
        let result = unsafe { parts.view.ExecuteScript(&HSTRING::from(script), &handler) };
        if let Err(error) = result {
            eprintln!("{error}");
        }
    }

    pub fn on_loaded(&self, run: impl Fn() + 'static) {
        *self.0.on_loaded.borrow_mut() = Some(Rc::new(run));
    }

    pub fn on_end(&self, run: impl Fn(End) + 'static) {
        *self.0.on_end.borrow_mut() = Some(Rc::new(run));
    }

    /// Ends it, whatever it does. This comes from the page itself at times, so it goes later.
    pub fn terminate(&self) {
        self.0.is_over.set(true);
        // Only this ends the process of a page that hangs. Closing it would wait.
        self.call("Page.crash", &json!({}), |_| {});
        let page = self.0.clone();
        let timer = Rc::new(RefCell::new(None));
        let own = timer.clone();
        *timer.borrow_mut() = Some(Timer::new(PATIENCE, move || {
            if let Some(parts) = page.parts.take() {
                // SAFETY: the page belongs to this thread.
                let _ = unsafe { parts.controller.Close() };
            }
            own.borrow_mut().take();
        }));
    }

    pub fn resize(&self, width: u32, height: u32) {
        self.0.window.resize(width, height);
        self.0.fit();
    }

    /// A page that nobody sees draws nothing.
    pub fn show(&self, is_visible: bool) {
        self.0.is_visible.set(is_visible);
        self.0.fit();
    }

    /// Something of the DevTools protocol. `done` does not hear about an error.
    pub fn call(&self, method: &str, with: &Value, done: impl FnOnce(&str) + 'static) {
        let Some(parts) = self.0.parts() else {
            return;
        };
        let name = method.to_owned();
        let weak = Rc::downgrade(&self.0);
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, text| {
                match result {
                    Ok(()) => done(&text),
                    Err(error) if weak.upgrade().is_some_and(|page| !page.is_over.get()) => {
                        eprintln!("{name}: {error}");
                    }
                    Err(_) => {}
                }
                Ok(())
            }));
        let (method, with) = (HSTRING::from(method), HSTRING::from(with.to_string()));
        // SAFETY: the texts live longer than the call, and the handler belongs to this thread.
        let result = unsafe {
            parts
                .view
                .CallDevToolsProtocolMethod(&method, &with, &handler)
        };
        if let Err(error) = result {
            eprintln!("{method}: {error}");
        }
    }

    /// Hears an event of the DevTools protocol as long as the page lives. Only for a page that is
    /// there.
    pub fn hear(&self, event: &str, run: impl Fn(&str) + 'static) {
        let Some(parts) = self.0.parts() else {
            return;
        };
        let handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, told| {
                let told = told.ok_or(E_POINTER)?;
                // SAFETY: it is valid while this runs.
                run(&text(|text| unsafe { told.ParameterObjectAsJson(text) }));
                Ok(())
            }));
        let mut token = 0;
        // SAFETY: the name lives longer than the call, and the handler belongs to this thread.
        let result = unsafe {
            parts
                .view
                .GetDevToolsProtocolEventReceiver(&HSTRING::from(event))
                .and_then(|events| events.add_DevToolsProtocolEventReceived(&handler, &mut token))
        };
        if let Err(error) = result {
            eprintln!("{event}: {error}");
        }
    }
}

impl Page {
    /// A copy, so that nothing is borrowed while the engine works.
    fn parts(&self) -> Option<Parts> {
        self.parts.borrow().clone()
    }

    fn start(
        self: &Rc<Self>,
        engine: &ICoreWebView2Environment,
        controller: ICoreWebView2Controller,
        script: &str,
        hear: Hear,
    ) -> Result<()> {
        // SAFETY: the page belongs to this thread.
        unsafe {
            let view = controller.CoreWebView2()?;
            self.protect(engine, &view, hear)?;
            // The size of a widget is in pixels of the deck, whatever the desktop uses.
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller3>() {
                controller.SetShouldDetectMonitorScaleChanges(false)?;
                controller.SetRasterizationScale(1.)?;
            }
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
                controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    ..COREWEBVIEW2_COLOR::default()
                })?;
            }
            *self.parts.borrow_mut() = Some(Parts { controller, view });
            self.fit();
        }
        self.stay(HSTRING::from(script));
        Ok(())
    }

    /// Refuses other addresses for the page itself before anybody asks a server for them. The
    /// engine tells us about them as well, but does not wait for an answer: the server would hear
    /// the address, which can have anything in it. The page starts when this works.
    fn stay(self: &Rc<Self>, script: HSTRING) {
        let view = View(self.clone());
        let weak = Rc::downgrade(self);
        view.hear("Fetch.requestPaused", move |text| {
            let request = serde_json::from_str::<Value>(text).unwrap_or_default();
            if let Some(page) = weak.upgrade() {
                let with = json!({"requestId": request["requestId"], "errorReason": "Aborted"});
                View(page).call("Fetch.failRequest", &with, |_| {});
            }
        });
        let patterns = ["http://*", "https://*"];
        let patterns = patterns.map(|own| json!({"urlPattern": own, "resourceType": "Document"}));
        let weak = Rc::downgrade(self);
        view.call("Fetch.enable", &json!({"patterns": patterns}), move |_| {
            if let Some(page) = weak.upgrade()
                && let Err(error) = page.add(&script)
            {
                eprintln!("a page does not open: {error}");
                page.end(End::Crash);
            }
        });
    }

    fn add(self: &Rc<Self>, script: &HSTRING) -> Result<()> {
        let parts = self.parts().ok_or(E_POINTER)?;
        let weak = Rc::downgrade(self);
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, _| {
                let Some(page) = weak.upgrade() else {
                    return Ok(());
                };
                result?;
                page.is_ready.set(true);
                if page.is_wanted.get() {
                    page.load();
                }
                Ok(())
            },
        ));
        // SAFETY: the script lives longer than the call, and the handler belongs to this thread.
        unsafe {
            parts
                .view
                .AddScriptToExecuteOnDocumentCreated(script, &handler)
        }
    }

    fn load(&self) {
        let address = HSTRING::from(files::root(&self.rules.host) + "index.html");
        if let Some(parts) = self.parts()
            // SAFETY: the address lives longer than the call.
            && let Err(error) = unsafe { parts.view.Navigate(&address) }
        {
            eprintln!("{error}");
        }
    }

    fn fit(&self) {
        let Some(parts) = self.parts() else {
            return;
        };
        // SAFETY: the page belongs to this thread.
        let result = unsafe {
            parts
                .controller
                .SetBounds(self.window.inside())
                .and_then(|()| parts.controller.SetIsVisible(self.is_visible.get()))
        };
        if let Err(error) = result {
            eprintln!("{error}");
        }
    }

    fn end(&self, end: End) {
        let run = self.on_end.borrow().clone();
        if let Some(run) = run
            && !self.is_over.replace(true)
        {
            run(end);
        }
    }

    /// The page keeps to its own files and servers, and gets nothing else from the computer.
    fn protect(
        self: &Rc<Self>,
        engine: &ICoreWebView2Environment,
        view: &ICoreWebView2,
        hear: Hear,
    ) -> Result<()> {
        let mut token = 0;
        let root = files::root(&self.rules.host);
        // SAFETY: all handlers belong to this thread, and what they get is valid while they run.
        unsafe {
            let settings = view.Settings()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetIsBuiltInErrorPageEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            // alert() and the like would open a window.
            settings.SetAreDefaultScriptDialogsEnabled(false)?;

            let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, told| {
                let told = told.ok_or(E_POINTER)?;
                hear(&text(|text| told.TryGetWebMessageAsString(text)));
                Ok(())
            }));
            view.add_WebMessageReceived(&handler, &mut token)?;

            let handler = NavigationStartingEventHandler::create(Box::new(move |_, going| {
                let going = going.ok_or(E_POINTER)?;
                if !text(|text| going.Uri(text)).starts_with(&root) {
                    going.SetCancel(true)?;
                }
                Ok(())
            }));
            view.add_NavigationStarting(&handler, &mut token)?;
            let handler = NavigationStartingEventHandler::create(Box::new(|_, going| {
                going.ok_or(E_POINTER)?.SetCancel(true)
            }));
            view.add_FrameNavigationStarting(&handler, &mut token)?;

            let (own, engine) = (self.rules.clone(), engine.clone());
            let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, asked| {
                let asked = asked.ok_or(E_POINTER)?;
                let address = text(|text| asked.Request().and_then(|request| request.Uri(text)));
                if let Some(answer) = own.answer(&engine, &address)? {
                    asked.SetResponse(&answer)?;
                }
                Ok(())
            }));
            view.add_WebResourceRequested(&handler, &mut token)?;
            let all = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            match view.cast::<ICoreWebView2_22>() {
                Ok(view) => view.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    w!("*"),
                    all,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
                )?,
                Err(_) => view.AddWebResourceRequestedFilter(w!("*"), all)?,
            }

            let handler = NewWindowRequestedEventHandler::create(Box::new(|_, wanted| {
                wanted.ok_or(E_POINTER)?.SetHandled(true)
            }));
            view.add_NewWindowRequested(&handler, &mut token)?;
            let handler = PermissionRequestedEventHandler::create(Box::new(|_, asked| {
                let asked = asked.ok_or(E_POINTER)?;
                asked.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)
            }));
            view.add_PermissionRequested(&handler, &mut token)?;
            if let Ok(view) = view.cast::<ICoreWebView2_4>() {
                let handler = DownloadStartingEventHandler::create(Box::new(|_, starting| {
                    let starting = starting.ok_or(E_POINTER)?;
                    starting.SetCancel(true)?;
                    starting.SetHandled(true)
                }));
                view.add_DownloadStarting(&handler, &mut token)?;
            }

            let weak = Rc::downgrade(self);
            let handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                let run = weak
                    .upgrade()
                    .and_then(|page| page.on_loaded.borrow().clone());
                if let Some(run) = run {
                    run();
                }
                Ok(())
            }));
            view.add_NavigationCompleted(&handler, &mut token)?;
            follow(view, Rc::downgrade(self))
        }
    }
}

/// Tells when the process of the page is gone.
fn follow(view: &ICoreWebView2, page: Weak<Page>) -> Result<()> {
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, failed| {
        let failed = failed.ok_or(E_POINTER)?;
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
        // SAFETY: it is valid while this runs, and writes to our own values.
        unsafe {
            failed.ProcessFailedKind(&mut kind)?;
            if let Ok(failed) = failed.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                failed.Reason(&mut reason)?;
            }
        }
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
            // All pages are gone with it. The plugin host starts all of it again.
            eprintln!("WebView2 crashed");
            main_thread::leave(1);
        }
        let page = page.upgrade();
        if let Some(page) = page
            && kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
        {
            let end = match reason {
                COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => End::Memory,
                _ => End::Crash,
            };
            // Not in here: this may ask the engine for things while it still cleans up.
            main_thread::soon(move || page.end(end));
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: the handler belongs to this thread.
    unsafe { view.add_ProcessFailed(&handler, &mut token) }
}

impl Rules {
    /// Whether the engine may ask a server itself. The policy says the same, this is for what it
    /// forgets.
    fn allows(&self, address: &Url) -> bool {
        let host = address.host_str().unwrap_or_default();
        match address.scheme() {
            "data" | "blob" => true,
            scheme => is_server(scheme, host, address.port(), &self.servers),
        }
    }

    /// None when the engine may go on.
    fn answer(
        &self,
        engine: &ICoreWebView2Environment,
        address: &str,
    ) -> Result<Option<ICoreWebView2WebResourceResponse>> {
        let refuse = |status, why| {
            // SAFETY: the texts are constants.
            unsafe { engine.CreateWebResourceResponse(None, status, why, w!("")) }.map(Some)
        };
        let Ok(address) = Url::parse(address) else {
            return refuse(403, w!("Forbidden"));
        };
        if address.scheme() == SCHEME && address.host_str() != Some(&self.host) {
            // Files of another page. The engine has no other way to get them, so this fails.
            return Ok(None);
        }
        if address.scheme() != SCHEME {
            return if self.allows(&address) {
                Ok(None)
            } else {
                refuse(403, w!("Forbidden"))
            };
        }
        let Some((bytes, kind)) = self.files.read(address.path()) else {
            eprintln!("there is no file {}", address.path());
            return refuse(404, w!("Not Found"));
        };
        let headers = format!(
            "Content-Type: {kind}\r\nContent-Security-Policy: {}\r\nCache-Control: no-store\r\n\
             X-DNS-Prefetch-Control: off",
            self.policy
        );
        // SAFETY: Windows copies the bytes, and the headers live longer than the call.
        unsafe {
            let stream = SHCreateMemStream(Some(&bytes)).ok_or(E_POINTER)?;
            let headers = HSTRING::from(headers);
            engine
                .CreateWebResourceResponse(&stream, 200, w!("OK"), &headers)
                .map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_are_strangers_and_keep_to_their_servers() {
        let files = || Files::Folder("x".into());
        let (one, two) = (
            Room::new(files(), &[]),
            Room::new(files(), &["example.org".into()]),
        );
        assert_ne!(one.0.host, two.0.host);
        let allows = |room: &Room, address: &str| room.0.allows(&Url::parse(address).unwrap());
        assert!(allows(&one, "data:text/plain,a") && allows(&two, "https://example.org/a"));
        for address in [
            "http://example.org/",
            "file:///C:/a",
            "usrdeck://other/index.html",
        ] {
            assert!(!allows(&one, address), "{address}");
        }
        assert!(!allows(&two, "https://example.com/"));
    }
}
