// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings pages of plugins in the format of Elgato. They have the files of their plugin, and
//! connect to the plugin host over its WebSocket.

use std::cell::Cell;
use std::rc::Rc;

use ::windows::Win32::Foundation::E_POINTER;
use ::windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    ExecuteScriptCompletedHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler, take_pwstr,
};

use super::files::{Folder, address};
use super::window::Window;
use crate::PageStart;

/// The scripts of a page may be in modules, which count as another file.
const ARGUMENTS: &str = "--allow-file-access-from-files";

/// What all windows of one page have in common.
struct Common {
    environment: ICoreWebView2Environment,
    folder: Folder,
    title: String,
    size: (i32, i32),
}

type Then = Box<dyn FnOnce(&ICoreWebView2) -> Result<()>>;

pub fn is_installed() -> bool {
    let mut version = PWSTR::null();
    // SAFETY: Windows writes the pointer, and `take_pwstr` frees it.
    unsafe {
        GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version).is_ok()
            && !take_pwstr(version).is_empty()
    }
}

/// Opens the window. The page follows when the messages of the window are handled.
pub fn open(start: &PageStart) -> Result<Window> {
    let size = start.size.unwrap_or((500, 650));
    let window = Window::open(&start.title, size, true)?;
    let folder = Folder::new(&start.folder)?;
    let (title, page) = (start.title.clone(), HSTRING::from(address(&start.page)));
    let script = HSTRING::from(start.script());

    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the options are not used by anybody else yet. Reports about crashes stay here.
    unsafe {
        options.set_additional_browser_arguments(ARGUMENTS.into());
        options.set_is_custom_crash_reporting_enabled(true);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let kept = HSTRING::from(usrdeck_core::paths::state().join("webview2").as_path());
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let begin = || {
                result?;
                let common = Rc::new(Common {
                    environment: environment.ok_or(E_POINTER)?,
                    folder,
                    title,
                    size,
                });
                let load = Box::new(move |view: &ICoreWebView2| {
                    connect_once(view, script)?;
                    // SAFETY: the address lives longer than the call.
                    unsafe { view.Navigate(&page) }
                });
                fill(&common, window, load)
            };
            end_if_wrong(window, begin());
            Ok(())
        },
    ));
    // SAFETY: the texts live longer than the call, and the handler belongs to this thread.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &kept, &options, &handler)?;
    }
    Ok(window)
}

fn end_if_wrong(window: Window, result: Result<()>) {
    if let Err(error) = result {
        eprintln!("the page does not open: {error}");
        window.close();
    }
}

/// Puts an empty page into a window, and tells `then` when it is there.
fn fill(common: &Rc<Common>, window: Window, then: Then) -> Result<()> {
    let shared = common.clone();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let begin = || {
                result?;
                let controller: ICoreWebView2Controller = controller.ok_or(E_POINTER)?;
                // SAFETY: the page belongs to this thread.
                let view = unsafe { controller.CoreWebView2()? };
                protect(&shared, &view, window)?;
                window.fill(controller)?;
                then(&view)
            };
            end_if_wrong(window, begin());
            Ok(())
        },
    ));
    // SAFETY: the window is ours, and the handler belongs to this thread.
    unsafe {
        match common.environment.cast::<ICoreWebView2Environment10>() {
            Ok(environment) => {
                let options = environment.CreateCoreWebView2ControllerOptions()?;
                // Nothing on the disk: the plugin has its settings from usrdeck.
                options.SetIsInPrivateModeEnabled(true)?;
                environment.CreateCoreWebView2ControllerWithOptions(window.0, &options, &handler)
            }
            // WebView2 from before 2022.
            Err(_) => common
                .environment
                .CreateCoreWebView2Controller(window.0, &handler),
        }
    }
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

/// Reads a text that Windows allocated.
fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut text = PWSTR::null();
    match read(&mut text) {
        Ok(()) => take_pwstr(text),
        Err(_) => String::new(),
    }
}

fn flag(read: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut flag = BOOL::default();
    read(&mut flag).is_ok() && flag.as_bool()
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

/// The page keeps to the files of its plugin and gets nothing else from the computer.
fn protect(common: &Rc<Common>, view: &ICoreWebView2, window: Window) -> Result<()> {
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
            let later = wanted.GetDeferral()?;
            let window = Window::open(&own.title, own.size, false)?;
            let give = move |view: &ICoreWebView2| {
                wanted.SetNewWindow(view)?;
                later.Complete()
            };
            fill(&own, window, Box::new(give))
        }));
        view.add_NewWindowRequested(&handler, &mut token)?;

        let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            window.close();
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
