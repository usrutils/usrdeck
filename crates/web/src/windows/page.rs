// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pages of plugins in the format of Elgato: settings pages in a window, and plugins that are a page
//! themselves. They have the files of their plugin, and connect to the plugin host over its
//! WebSocket.

use std::cell::Cell;
use std::rc::Rc;

use ::windows::Win32::Foundation::E_POINTER;
use ::windows::core::{HSTRING, Interface, Result, w};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler,
};

use super::engine::{self, Kind, flag, text};
use super::files::{Folder, address};
use super::main_thread;
use super::window::{Hidden, Window};
use crate::PageStart;

/// What all windows of one page have in common.
struct Common {
    environment: ICoreWebView2Environment,
    folder: Folder,
    title: String,
    size: (i32, i32),
}

thread_local! {
    /// The page of a plugin, which would end when nobody has it.
    static PLUGIN: Cell<Option<ICoreWebView2Controller>> = const { Cell::new(None) };
}

type Then = Box<dyn FnOnce(&ICoreWebView2) -> Result<()>>;

/// Opens the window. The page follows when the messages of the window are handled.
pub fn open(start: &PageStart) -> Result<Window> {
    let size = start.size.unwrap_or((500, 650));
    let window = Window::open(&start.title, size, true)?;
    let folder = Folder::new(&start.folder)?;
    let (title, page) = (start.title.clone(), HSTRING::from(address(&start.page)));
    let script = HSTRING::from(start.script());
    engine::with(Kind::Pages, move |environment| {
        let common = Rc::new(Common {
            environment: environment.clone(),
            folder,
            title,
            size,
        });
        let load = Box::new(move |view: &ICoreWebView2| go(view, script, &page));
        fill(&common, window, load);
    });
    Ok(window)
}

/// A plugin that is a page. Nobody sees it, and the process ends with it.
pub fn open_plugin(start: &PageStart) -> Result<Hidden> {
    let window = Hidden::open()?;
    let folder = Folder::new(&start.folder)?;
    let page = HSTRING::from(address(&start.page));
    let script = HSTRING::from(start.script());
    window.resize(640, 480);
    let (parent, area) = (window.0, window.inside());
    engine::with(Kind::Pages, move |environment| {
        let common = Rc::new(Common {
            environment: environment.clone(),
            folder,
            title: String::new(),
            size: (0, 0),
        });
        engine::new_page(environment, parent, move |result| {
            let result = result.and_then(|controller| {
                // SAFETY: the page belongs to this thread.
                unsafe {
                    controller.SetBounds(area)?;
                    let view = controller.CoreWebView2()?;
                    protect(&common, &view, None)?;
                    end_with(&view)?;
                    go(&view, script, &page)?;
                }
                PLUGIN.set(Some(controller));
                Ok(())
            });
            if let Err(error) = result {
                eprintln!("the page does not open: {error}");
                main_thread::leave(1);
            }
        });
    });
    Ok(window)
}

/// Closes the page of a plugin.
pub fn clear() {
    if let Some(controller) = PLUGIN.take() {
        // SAFETY: the page belongs to this thread, and nobody uses it any more.
        let _ = unsafe { controller.Close() };
    }
}

/// The plugin host starts the plugin again when its page crashed.
fn end_with(view: &ICoreWebView2) -> Result<()> {
    let handler = ProcessFailedEventHandler::create(Box::new(|_, failed| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        // SAFETY: it is valid while this runs, and writes to our own value.
        unsafe { failed.ok_or(E_POINTER)?.ProcessFailedKind(&mut kind)? };
        if matches!(
            kind,
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
        ) {
            eprintln!("the page crashed");
            main_thread::leave(1);
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: the handler belongs to this thread.
    unsafe { view.add_ProcessFailed(&handler, &mut token) }
}

fn go(view: &ICoreWebView2, script: HSTRING, page: &HSTRING) -> Result<()> {
    connect_once(view, script)?;
    // SAFETY: the address lives longer than the call.
    unsafe { view.Navigate(page) }
}

fn end_if_wrong(window: Window, result: Result<()>) {
    if let Err(error) = result {
        eprintln!("the page does not open: {error}");
        window.close();
    }
}

/// Puts an empty page into a window, and tells `then` when it is there.
fn fill(common: &Rc<Common>, window: Window, then: Then) {
    let shared = common.clone();
    engine::new_page(&common.environment, window.0, move |result| {
        let result = result.and_then(|controller| {
            // SAFETY: the page belongs to this thread.
            let view = unsafe { controller.CoreWebView2()? };
            protect(&shared, &view, Some(window))?;
            window.fill(controller)?;
            then(&view)
        });
        end_if_wrong(window, result);
    });
}

/// Runs the script when the first page is there.
fn connect_once(view: &ICoreWebView2, script: HSTRING) -> Result<()> {
    let is_done = Cell::new(false);
    let handler = NavigationCompletedEventHandler::create(Box::new(move |view, _| {
        let Some(view) = view.filter(|_| !is_done.replace(true)) else {
            return Ok(());
        };
        let done = ExecuteScriptCompletedHandler::create(Box::new(|result, _| {
            if let Err(error) = result {
                eprintln!("{error}");
            }
            Ok(())
        }));
        // SAFETY: the script lives longer than the call.
        unsafe { view.ExecuteScript(&script, &done) }
    }));
    let mut token = 0;
    // SAFETY: the handler belongs to this thread.
    unsafe { view.add_NavigationCompleted(&handler, &mut token) }
}

fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// Everything on the internet opens in the usual browser, if somebody clicked on it.
fn open_outside(address: &str, is_clicked: bool) {
    if is_web(address)
        && is_clicked
        && let Err(error) = usrdeck_core::process::open(address)
    {
        eprintln!("the browser does not open: {error}");
    }
}

impl Common {
    fn is_own(&self, address: &str) -> bool {
        address.starts_with("about:") || self.folder.has(address)
    }
}

/// The page keeps to the files of its plugin and gets nothing else from the computer. Without a
/// window it cannot open others.
fn protect(common: &Rc<Common>, view: &ICoreWebView2, window: Option<Window>) -> Result<()> {
    let mut token = 0;
    // SAFETY: all handlers belong to this thread, and what they get is valid while they run.
    unsafe {
        let settings = view.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            settings.SetIsGeneralAutofillEnabled(false)?;
            settings.SetIsPasswordAutosaveEnabled(false)?;
        }

        let own = common.clone();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, going| {
            let going = going.ok_or(E_POINTER)?;
            let address = text(|text| going.Uri(text));
            if !own.is_own(&address) {
                going.SetCancel(true)?;
                open_outside(&address, flag(|flag| going.IsUserInitiated(flag)));
            }
            Ok(())
        }));
        view.add_NavigationStarting(&handler, &mut token)?;

        // Pages in a frame, such as a video, are part of the page.
        let own = common.clone();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, going| {
            let going = going.ok_or(E_POINTER)?;
            let address = text(|text| going.Uri(text));
            let is_part = ["data:", "blob:"]
                .iter()
                .any(|kind| address.starts_with(kind));
            if !is_web(&address) && !is_part && !own.is_own(&address) {
                going.SetCancel(true)?;
            }
            Ok(())
        }));
        view.add_FrameNavigationStarting(&handler, &mut token)?;

        let own = common.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, asked| {
            let asked = asked.ok_or(E_POINTER)?;
            let request = asked.Request()?;
            if !own.folder.has(&text(|text| request.Uri(text))) {
                let answer = own.environment.CreateWebResourceResponse(
                    None,
                    403,
                    w!("Forbidden"),
                    w!(""),
                )?;
                asked.SetResponse(&answer)?;
            }
            Ok(())
        }));
        view.add_WebResourceRequested(&handler, &mut token)?;
        let all = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
        match view.cast::<ICoreWebView2_22>() {
            Ok(view) => view.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("file://*"),
                all,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => view.AddWebResourceRequestedFilter(w!("file://*"), all)?,
        }

        // `window.open()`. The new page can talk to the one that opened it.
        let own = common.clone();
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, wanted| {
            let wanted = wanted.ok_or(E_POINTER)?;
            wanted.SetHandled(true)?;
            let address = text(|text| wanted.Uri(text));
            if !address.is_empty() && !own.is_own(&address) {
                open_outside(&address, flag(|flag| wanted.IsUserInitiated(flag)));
                return Ok(());
            }
            if window.is_none() {
                return Ok(());
            }
            let later = wanted.GetDeferral()?;
            let window = Window::open(&own.title, own.size, false)?;
            let give = move |view: &ICoreWebView2| {
                wanted.SetNewWindow(view)?;
                later.Complete()
            };
            fill(&own, window, Box::new(give));
            Ok(())
        }));
        view.add_NewWindowRequested(&handler, &mut token)?;

        let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            if let Some(window) = window {
                window.close();
            }
            Ok(())
        }));
        view.add_WindowCloseRequested(&handler, &mut token)?;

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
    }
    Ok(())
}
