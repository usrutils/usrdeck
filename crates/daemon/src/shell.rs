// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A window that nobody sees. Windows tells it about the end of the session and about clicks on the
//! icon in the tray, and asks it to close before an installer replaces the files.

use std::cell::{Cell, RefCell};
use std::io;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use usrdeck_core::ipc::Call;
use usrdeck_core::process::windows::wide;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONHIDE, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CheckMenuRadioItem, CreateIconIndirect,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HICON, HMENU, ICONINFO, KillTimer, MF_BYPOSITION,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, SetMenuDefaultItem, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_ENDSESSION, WM_NULL, WM_QUERYENDSESSION, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::tray::menu::{Entry, Menu, What};
use crate::tray::{View, icon, tip};

/// Something is in `ORDERS`.
const ORDER: u32 = WM_APP + 1;
/// From the icon.
const CLICK: u32 = WM_APP + 2;
const ICON: u32 = 1;
/// The space bar or Enter on the icon.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// Takes away an icon that is only there for a notification.
const TIMER: usize = 1;
const NOTE_TIME: u32 = 15_000;
/// So long others wait for this thread at most. It is busy while its menu is open.
const PATIENCE: Duration = Duration::from_secs(2);

/// What a click asks for. None: the editor.
pub type Click = Box<dyn Fn(Option<Call>) + Send>;

pub enum Order {
    /// Before the first `Show`.
    Clicks(Click),
    /// None: no icon. The answer comes when it is done.
    Show(Option<Box<View>>, Option<Sender<bool>>),
    Notify(String, String, Sender<bool>),
}

static ORDERS: Mutex<Vec<Order>> = Mutex::new(Vec::new());
/// A number, because a pointer cannot be shared.
static WINDOW: OnceLock<usize> = OnceLock::new();

/// `stop` is called when the program should end.
pub fn start(stop: fn()) -> io::Result<()> {
    let (sender, ready) = channel();
    thread::Builder::new()
        .name("window".into())
        .spawn(move || run(stop, &sender))?;
    let window = ready.recv().map_err(io::Error::other)??;
    let _ = WINDOW.set(window);
    Ok(())
}

/// False: there is no window.
pub fn send(order: Order) -> bool {
    let Some(window) = WINDOW.get() else {
        return false;
    };
    let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
    orders.push(order);
    // SAFETY: a message for a window that is gone is only an error.
    unsafe { PostMessageW(*window as HWND, ORDER, 0, 0) != 0 }
}

/// Waits for it, such as at the end of the program, or a dead icon would stay in the tray.
pub fn remove_icon() {
    let (done, wait) = channel();
    if send(Order::Show(None, Some(done))) {
        let _ = wait.recv_timeout(PATIENCE);
    }
}

/// False: it cannot be shown.
pub fn notify(title: &str, text: &str) -> bool {
    let (done, wait) = channel();
    send(Order::Notify(title.into(), text.into(), done))
        && wait.recv_timeout(PATIENCE).unwrap_or_default()
}

struct State {
    window: HWND,
    stop: fn(),
    /// Windows sends it to all when the taskbar is new, such as after a crash.
    taskbar_created: u32,
    clicks: RefCell<Option<Click>>,
    view: RefCell<Option<Box<View>>>,
    menu: RefCell<Menu>,
    icon: Cell<HICON>,
    is_there: Cell<bool>,
}

thread_local! {
    static STATE: RefCell<Option<&'static State>> = const { RefCell::new(None) };
}

fn run(stop: fn(), ready: &Sender<io::Result<usize>>) {
    // SAFETY: all names end with a zero and live longer than the calls. The state stays for the
    // whole program, because Windows calls back until then.
    unsafe {
        // Sharp icons and menus on every screen.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide("usrdeckd");
        let instance = GetModuleHandleW(null());
        let kind = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..WNDCLASSW::default()
        };
        // A window only for messages would not hear about the end of the session.
        let window = if RegisterClassW(&kind) == 0 {
            null_mut()
        } else {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            let _ = ready.send(Err(io::Error::last_os_error()));
            return;
        }
        let state: &'static State = Box::leak(Box::new(State {
            window,
            stop,
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            clicks: RefCell::default(),
            view: RefCell::default(),
            menu: RefCell::default(),
            icon: Cell::new(null_mut()),
            is_there: Cell::new(false),
        }));
        STATE.set(Some(state));
        let _ = ready.send(Ok(window as usize));
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // It is empty while the window is made.
    let state = STATE.with_borrow(|state| *state);
    if let Some(state) = state {
        match message {
            ORDER => return state.obey(),
            CLICK => return state.click(lparam as u32 & 0xffff),
            WM_TIMER => return state.end_note(),
            WM_QUERYENDSESSION => return 1,
            WM_ENDSESSION if wparam != 0 => {
                (state.stop)();
                // Windows ends the program as soon as this returns. It ends before by itself.
                thread::sleep(Duration::from_secs(5));
                return 0;
            }
            WM_CLOSE => {
                (state.stop)();
                return 0;
            }
            _ if message == state.taskbar_created => {
                if state.is_there.replace(false) {
                    state.show();
                }
                return 0;
            }
            _ => {}
        }
    }
    // SAFETY: these are the values that came.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

impl State {
    fn obey(&self) -> LRESULT {
        let orders = std::mem::take(&mut *ORDERS.lock().unwrap_or_else(PoisonError::into_inner));
        for order in orders {
            match order {
                Order::Clicks(clicks) => *self.clicks.borrow_mut() = Some(clicks),
                Order::Show(view, done) => {
                    if let Some(view) = &view {
                        self.menu.borrow_mut().update(view);
                    }
                    *self.view.borrow_mut() = view;
                    self.show();
                    if let Some(done) = done {
                        let _ = done.send(true);
                    }
                }
                Order::Notify(title, text, done) => {
                    let _ = done.send(self.note(&title, &text));
                }
            }
        }
        0
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON,
            ..NOTIFYICONDATAW::default()
        }
    }

    /// Makes the icon as it should be.
    fn show(&self) {
        let view = self.view.borrow();
        let Some(view) = view.as_ref() else {
            return self.hide();
        };
        self.put(&tip(view));
    }

    fn hide(&self) {
        if self.is_there.replace(false) {
            // SAFETY: the data says its size.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
        }
    }

    fn put(&self, tip: &str) -> bool {
        if self.icon.get().is_null() {
            self.icon.set(draw());
        }
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = CLICK;
        data.hIcon = self.icon.get();
        fill(&mut data.szTip, tip);
        // SAFETY: the data says its size, and the icon is there until the end.
        unsafe {
            if self.is_there.get() && Shell_NotifyIconW(NIM_MODIFY, &data) != 0 {
                return true;
            }
            let is_there = Shell_NotifyIconW(NIM_ADD, &data) != 0;
            if is_there {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &data);
            }
            // Without a taskbar yet, `taskbar_created` brings it later.
            self.is_there.set(is_there || self.view.borrow().is_some());
            is_there
        }
    }

    fn note(&self, title: &str, text: &str) -> bool {
        let has_icon = self.view.borrow().is_some();
        if !has_icon && !self.put("usrdeck") {
            return false;
        }
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_NONE;
        fill(&mut data.szInfoTitle, title);
        // Without a text there would be no notification at all.
        fill(&mut data.szInfo, if text.is_empty() { " " } else { text });
        // SAFETY: the data says its size, and the window is there.
        unsafe {
            let is_shown = Shell_NotifyIconW(NIM_MODIFY, &data) != 0;
            if !has_icon {
                SetTimer(self.window, TIMER, NOTE_TIME, None);
            }
            is_shown
        }
    }

    /// The notification is gone. So is its icon, if it was only there for it.
    fn end_note(&self) -> LRESULT {
        // SAFETY: the window is there.
        unsafe { KillTimer(self.window, TIMER) };
        if self.view.borrow().is_none() {
            self.hide();
        }
        0
    }

    fn click(&self, what: u32) -> LRESULT {
        match what {
            NIN_SELECT | NIN_KEYSELECT => self.choose(&What::Open),
            WM_CONTEXTMENU => {
                if let Some(what) = self.ask() {
                    self.choose(&what);
                }
            }
            NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE | NIN_BALLOONUSERCLICK => {
                self.end_note();
            }
            _ => {}
        }
        0
    }

    fn choose(&self, what: &What) {
        let call = what.clone().call();
        if call.is_none() && *what != What::Open {
            return;
        }
        if call.is_none() {
            // The click was for us, and the editor may come to the front in its place.
            // SAFETY: only a constant goes in.
            unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        }
        if let Some(clicks) = self.clicks.borrow().as_ref() {
            clicks(call);
        }
    }

    /// Shows the menu until something is chosen. Orders arrive meanwhile, so nothing may be
    /// borrowed then.
    fn ask(&self) -> Option<What> {
        // SAFETY: the menu is there until it is destroyed, together with those inside of it.
        let id = unsafe {
            let menu = build(&self.menu.borrow().entries);
            if menu.is_null() {
                return None;
            }
            let mut place = POINT::default();
            GetCursorPos(&mut place);
            // Otherwise it would stay open after a click elsewhere.
            SetForegroundWindow(self.window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let id = TrackPopupMenu(menu, flags, place.x, place.y, 0, self.window, null());
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            id
        };
        self.menu.borrow().what(id).cloned()
    }
}

/// # Safety
/// Somebody has to destroy it.
unsafe fn build(entries: &[Entry]) -> HMENU {
    // SAFETY: all texts end with a zero and are copied.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return menu;
        }
        let mut chosen = None;
        for (place, entry) in entries.iter().enumerate() {
            if entry.is_on == Some(true) {
                chosen = Some(place as u32);
            }
            if entry.is_separator {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                continue;
            }
            // One `&` marks the letter for the keyboard, two are the character.
            let label = wide(entry.label.replace('&', "&&"));
            if entry.children.is_empty() {
                AppendMenuW(menu, MF_STRING, entry.id as usize, label.as_ptr());
            } else {
                let below = build(&entry.children);
                AppendMenuW(menu, MF_POPUP | MF_STRING, below as usize, label.as_ptr());
            }
        }
        if let Some(chosen) = chosen {
            let last = entries.len() as u32 - 1;
            CheckMenuRadioItem(menu, 0, last, chosen, MF_BYPOSITION);
        } else if entries.iter().all(|entry| entry.is_on.is_none()) {
            // The first one is what a click on the icon does.
            SetMenuDefaultItem(menu, 0, 1);
        }
        menu
    }
}

/// Our mark in the size of the tray.
fn draw() -> HICON {
    // SAFETY: the pictures are as large as it says, and the icon has its own copies.
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let (width, height, mut pixels) = icon::draw(size as usize);
        // ARGB with the first byte first is BGRA for Windows.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.reverse();
        }
        let color = CreateBitmap(width, height, 1, 32, pixels.as_ptr().cast());
        // All of it is seen. Its lines are full words of 16 pixels.
        let mask = vec![0_u8; (width as usize).div_ceil(16) * 2 * height as usize];
        let mask = CreateBitmap(width, height, 1, 1, mask.as_ptr().cast());
        let info = ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: color,
            ..ICONINFO::default()
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

/// As much as there is room for, with a zero at the end.
fn fill(room: &mut [u16], text: &str) {
    let mut length = 0;
    for letter in text.chars() {
        let mut buffer = [0; 2];
        let letter = letter.encode_utf16(&mut buffer);
        if length + letter.len() >= room.len() {
            break;
        }
        room[length..length + letter.len()].copy_from_slice(letter);
        length += letter.len();
    }
    room[length] = 0;
}

impl Drop for State {
    fn drop(&mut self) {
        // SAFETY: nobody uses the icon any more.
        unsafe { DestroyIcon(self.icon.get()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_ends_between_two_letters() {
        let mut room = [1; 5];
        fill(&mut room, "ab\u{1F600}cd");
        let smile: Vec<u16> = "ab\u{1F600}\0".encode_utf16().collect();
        assert_eq!(room[..], smile);
        let mut room = [1; 4];
        fill(&mut room, "ab\u{1F600}cd");
        assert_eq!(room[..3], [97, 98, 0]);
    }

    #[test]
    fn menus_and_icons_can_be_made() {
        let child = Entry {
            id: 7,
            label: "A & B".into(),
            is_on: Some(true),
            is_separator: false,
            children: Vec::new(),
        };
        let parent = Entry {
            id: 1,
            is_on: None,
            children: vec![child.clone(), child.clone()],
            ..child
        };
        // SAFETY: it is destroyed here.
        unsafe {
            let menu = build(&[parent]);
            assert!(!menu.is_null());
            assert_ne!(DestroyMenu(menu), 0);
        }
        // Drawing needs a desktop, which a test in the background may not have.
        draw();
    }
}
