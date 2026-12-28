// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The browser processes. Each kind of page has its own, because the rules differ. All processes
//! of usrdeck-web share them, which only works with the same arguments everywhere.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ::windows::Win32::Foundation::{E_POINTER, HWND};
use ::windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2CustomSchemeRegistration, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    take_pwstr,
};

use super::main_thread;
use crate::files::SCHEME;

/// Our windows are not on the screen, which is no reason to slow their pages down.
const AWAKE: &str = "--disable-features=CalculateNativeWinOcclusion \
    --disable-background-timer-throttling --disable-backgrounding-occluded-windows \
    --disable-renderer-backgrounding";
/// Colors go to the deck as they are, whatever the screen makes of them.
const PLAIN: &str = "--force-color-profile=srgb";
/// The scripts of a page may be in modules, which count as another file.
const FILES: &str = "--allow-file-access-from-files";
/// Without these, a page could tell something to a server by asking for its name, or learn the
/// addresses of this computer. The last one is the memory of a script, in MiB.
///
/// Workers that pages share would ask any page here for their files, also one with other rules.
const QUIET: &str = "--dns-prefetch-disable --disable-shared-workers \
    --force-webrtc-ip-handling-policy=disable_non_proxied_udp \
    --js-flags=--max-old-space-size=512";
/// There is nothing at port 1. Usually no proxy is used for this computer itself.
const NOWHERE: &str = "--proxy-server=socks5://127.0.0.1:1 --proxy-bypass-list=<-loopback>";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Pages of plugins, which are files.
    Pages,
    /// Code that talks to nobody.
    Closed,
    /// Code that may talk to some servers.
    Open,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Pages => "pages",
            Self::Closed => "closed",
            Self::Open => "open",
        }
    }

    fn arguments(self) -> String {
        match self {
            Self::Pages => format!("{AWAKE} {FILES}"),
            Self::Closed => format!("{AWAKE} {PLAIN} {QUIET} {NOWHERE}"),
            Self::Open => format!("{AWAKE} {PLAIN} {QUIET}"),
        }
    }
}

type Then = Box<dyn FnOnce(&ICoreWebView2Environment)>;

enum State {
    /// These wait for it.
    Starting(Vec<Then>),
    Here(ICoreWebView2Environment),
}

thread_local! {
    static ALL: RefCell<HashMap<Kind, State>> = RefCell::default();
}

pub fn is_installed() -> bool {
    let mut version = PWSTR::null();
    // SAFETY: Windows writes the pointer, and `take_pwstr` frees it.
    unsafe {
        GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version).is_ok()
            && !take_pwstr(version).is_empty()
    }
}

/// Hands over the engine, and starts it for the first page.
pub fn with(kind: Kind, then: impl FnOnce(&ICoreWebView2Environment) + 'static) {
    let mut then: Option<Then> = Some(Box::new(then));
    let mut is_first = false;
    let here = ALL.with_borrow_mut(|all| {
        let state = all.entry(kind).or_insert_with(|| {
            is_first = true;
            State::Starting(Vec::new())
        });
        match state {
            State::Here(environment) => Some(environment.clone()),
            State::Starting(waiting) => {
                waiting.extend(then.take());
                None
            }
        }
    });
    if let (Some(environment), Some(then)) = (here, then) {
        then(&environment);
    }
    if is_first && let Err(error) = start(kind) {
        give_up(&error);
    }
}

/// Lets go of the browser processes, which end when nobody has them.
pub fn clear() {
    drop(ALL.take());
}

/// No page works without it. usrdeckd says so and tries again later.
fn give_up(error: &::windows::core::Error) -> ! {
    eprintln!("WebView2 does not start: {error}");
    main_thread::leave(1);
}

fn start(kind: Kind) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the options are not used by anybody else yet. Reports about crashes stay here.
    unsafe {
        options.set_additional_browser_arguments(kind.arguments());
        options.set_is_custom_crash_reporting_enabled(true);
        if kind != Kind::Pages {
            let scheme = CoreWebView2CustomSchemeRegistration::new(SCHEME.into());
            // Each page has a host of its own, so that pages are strangers to each other. The
            // scheme does not count as secure, or pages could not use the plain http that many
            // devices at home speak.
            scheme.set_has_authority_component(true);
            // Without this, a page could not even fetch its own files. What belongs to another page
            // is refused where the files are read.
            scheme.set_allowed_origins(vec![format!("{SCHEME}://*")]);
            options.set_scheme_registrations(vec![Some(scheme.into())]);
        }
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = usrdeck_core::paths::state().join("webview2");
    let folder = HSTRING::from(folder.join(kind.name()).as_path());
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let environment = result
                .and_then(|()| environment.ok_or_else(|| E_POINTER.into()))
                .unwrap_or_else(|error| give_up(&error));
            let state = State::Here(environment.clone());
            let old = ALL.with_borrow_mut(|all| all.insert(kind, state));
            if let Some(State::Starting(waiting)) = old {
                for then in waiting {
                    then(&environment);
                }
            }
            Ok(())
        },
    ));
    // SAFETY: the texts live longer than the call, and the handler belongs to this thread.
    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &handler) }
}

/// Puts an empty page into a window. It leaves nothing on the disk.
pub fn new_page(
    environment: &ICoreWebView2Environment,
    window: HWND,
    then: impl FnOnce(Result<ICoreWebView2Controller>) + 'static,
) {
    let then = Rc::new(RefCell::new(Some(then)));
    let tell = move |result| {
        let then = then.borrow_mut().take();
        if let Some(then) = then {
            then(result);
        }
    };
    let later = tell.clone();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            later(result.and_then(|()| controller.ok_or_else(|| E_POINTER.into())));
            Ok(())
        },
    ));
    // SAFETY: the window is ours, and the handler belongs to this thread.
    let result = unsafe {
        match environment.cast::<ICoreWebView2Environment10>() {
            Ok(environment) => {
                environment
                    .CreateCoreWebView2ControllerOptions()
                    .and_then(|options| {
                        options.SetIsInPrivateModeEnabled(true)?;
                        environment
                            .CreateCoreWebView2ControllerWithOptions(window, &options, &handler)
                    })
            }
            // WebView2 from before 2022.
            Err(_) => environment.CreateCoreWebView2Controller(window, &handler),
        }
    };
    if let Err(error) = result {
        tell(Err(error));
    }
}

/// Reads a text that Windows allocated.
pub fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut text = PWSTR::null();
    match read(&mut text) {
        Ok(()) => take_pwstr(text),
        Err(_) => String::new(),
    }
}

pub fn flag(read: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut flag = BOOL::default();
    read(&mut flag).is_ok() && flag.as_bool()
}
