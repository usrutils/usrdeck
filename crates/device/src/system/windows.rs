// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Through the configuration manager. Port and speed are not known here, and Windows does not tell
//! which program has a device open.

use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use usrdeck_core::process::windows::{is_named, running};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_MapCrToWin32Err, CM_NOTIFY_ACTION,
    CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_0, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
    CM_Register_Notification, CR_SUCCESS, HCMNOTIFICATION,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
use windows_sys::Win32::Foundation::{ERROR_GEN_FAILURE, ERROR_SUCCESS};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC};

/// Windows needs a moment until a new device can be opened.
const SETTLE: Duration = Duration::from_millis(300);
/// Programs that take every deck they find, as they are called on the disk and by people. Others
/// can share the computer with usrdeck without using a deck, so they are not here.
const RIVALS: [(&str, &str); 3] = [
    ("StreamDeck", "The software of the maker"),
    ("OpenDeck", "OpenDeck"),
    ("mandoDeck", "mandoDeck"),
];

pub fn devices() -> Vec<String> {
    let class = &GUID_DEVINTERFACE_HID;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut length = 0;
    // SAFETY: the buffer is as long as it says. If more came in between, the call fails, and the
    // next look sees it.
    let list = unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut length, class, null(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0_u16; length as usize];
        let result = CM_Get_Device_Interface_ListW(class, null(), list.as_mut_ptr(), length, flags);
        if result != CR_SUCCESS {
            return Vec::new();
        }
        list
    };
    let names = list.split(|letter| *letter == 0);
    let mut names: Vec<String> = names
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    names.sort();
    names
}

pub fn port(_: &Path) -> (Option<String>, Option<u32>) {
    (None, None)
}

/// Every user may use HID devices here.
pub fn locked(_: &Path, _: &str) -> Option<String> {
    None
}

/// Only a guess, from the programs that run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    file: &'static str,
    name: &'static str,
}

impl Holder {
    pub fn find(_: &Path) -> Option<Self> {
        let running = running();
        RIVALS
            .into_iter()
            .find(|(file, _)| running.iter().any(|process| is_named(&process.name, file)))
            .map(|(file, name)| Self { file, name })
    }

    /// For the user. `deck` is its name.
    pub fn problem(&self, deck: &str) -> String {
        let (name, file) = (self.name, self.file);
        format!(
            "{name} is running and is probably using the {deck}. Quit it ({file}.exe), and usrdeck \
             takes over."
        )
    }

    pub fn is_still_there(&self) -> bool {
        running()
            .iter()
            .any(|process| is_named(&process.name, self.file))
    }
}

/// Also after sleep, because a deck can have lost its power then.
pub fn watch(changed: Box<dyn Fn() + Send>) -> io::Result<()> {
    let (sender, notices) = channel();
    thread::Builder::new()
        .name("hotplug".into())
        .spawn(move || {
            while notices.recv().is_ok() {
                thread::sleep(SETTLE);
                while notices.try_recv().is_ok() {}
                changed();
            }
        })?;
    // It is there until the end of the program, as Windows calls back until then.
    let sender: &'static Sender<()> = Box::leak(Box::new(sender));
    let context: *const Sender<()> = sender;

    let filter = CM_NOTIFY_FILTER {
        cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        u: CM_NOTIFY_FILTER_0 {
            DeviceInterface: CM_NOTIFY_FILTER_0_0 {
                ClassGuid: GUID_DEVINTERFACE_HID,
            },
        },
        ..CM_NOTIFY_FILTER::default()
    };
    let mut registered: HCMNOTIFICATION = Default::default();
    // SAFETY: the filter is copied, and the context lives as long as the program.
    unsafe {
        let result = CM_Register_Notification(
            &filter,
            context.cast(),
            Some(device_changed),
            &mut registered,
        );
        if result != CR_SUCCESS {
            let error = CM_MapCrToWin32Err(result, ERROR_GEN_FAILURE);
            return Err(io::Error::from_raw_os_error(error as i32));
        }
    }

    let recipient = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_changed),
        Context: context.cast_mut().cast(),
    };
    let mut registered: *mut core::ffi::c_void = null_mut();
    // SAFETY: the parameters are read during the call, and the context lives as long as the program.
    let result = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            (&raw const recipient).cast_mut().cast(),
            (&raw mut registered).cast(),
        )
    };
    if result != ERROR_SUCCESS {
        // Plugging in still works.
        let error = io::Error::from_raw_os_error(result as i32);
        eprintln!("usrdeck: cannot notice the end of sleep: {error}");
    }
    Ok(())
}

/// Must not take long, so another thread does the work.
unsafe extern "system" fn device_changed(
    _: HCMNOTIFICATION,
    context: *const core::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL {
        // SAFETY: `watch` gave it, and it is never freed.
        let _ = unsafe { &*context.cast::<Sender<()>>() }.send(());
    }
    ERROR_SUCCESS
}

unsafe extern "system" fn power_changed(
    context: *const core::ffi::c_void,
    what: u32,
    _: *const core::ffi::c_void,
) -> u32 {
    if what == PBT_APMRESUMEAUTOMATIC {
        // SAFETY: `watch` gave it, and it is never freed.
        let _ = unsafe { &*context.cast::<Sender<()>>() }.send(());
    }
    ERROR_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_can_be_asked() {
        // Without a deck there may be nothing to find, but it has to come back.
        devices();
        watch(Box::new(|| {})).unwrap();
        let holder = Holder {
            file: "StreamDeck",
            name: "The software of the maker",
        };
        assert!(!holder.is_still_there());
        assert!(holder.problem("deck").contains("probably"));
    }
}
