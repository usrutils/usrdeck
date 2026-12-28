// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Through `/sys`, `/proc` and `/dev`.

mod holder;
mod hotplug;

use std::fs;
use std::path::{Path, PathBuf};

use rustix::fs::{Access, access};

pub use holder::Holder;
pub use hotplug::watch;

const DEVICES: &str = "/sys/class/hidraw";

/// The names of all HID devices.
pub fn devices() -> Vec<String> {
    let entries = fs::read_dir(DEVICES).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

pub fn port(path: &Path) -> (Option<String>, Option<u32>) {
    let place = path.file_name().map(|name| Path::new(DEVICES).join(name));
    let Some(place) = place.and_then(|place| fs::canonicalize(place).ok()) else {
        return (None, None);
    };
    let (port, folder) = usb_port(&place);
    let speed = port.as_ref().and_then(|_| {
        let speed = fs::read_to_string(folder.join("speed")).ok()?;
        speed.trim().parse().ok()
    });
    (port, speed)
}

pub fn locked(path: &Path, name: &str) -> Option<String> {
    let result = access(path, Access::READ_OK | Access::WRITE_OK);
    result.is_err().then(|| {
        format!(
            "usrdeck may not use the {name}. Install the udev rule of usrdeck, then plug the deck \
             in again."
        )
    })
}

/// The name of the port and its folder, from a path such as
/// `/sys/devices/…/usb1/1-2/1-2.1/1-2.1:1.0/0003:0FD9:0084.0006/hidraw/hidraw5`.
fn usb_port(device: &Path) -> (Option<String>, PathBuf) {
    // `1-2.1:1.0` is an interface of what is plugged in at `1-2.1`.
    let port = device.ancestors().find_map(|folder| {
        let parent = folder.parent()?;
        let (port, interface) = (parent.file_name()?.to_str()?, folder.file_name()?.to_str()?);
        let is_interface = interface.strip_prefix(port)?.starts_with(':');
        (is_interface && port.contains('-')).then(|| (port.to_owned(), parent.to_owned()))
    });
    port.map_or_else(Default::default, |(port, folder)| (Some(port), folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_port() {
        let usb = "/sys/devices/pci0000:00/0000:03:00.0/usb1/1-2/1-2.1";
        let device = format!("{usb}/1-2.1:1.0/0003:0FD9:0084.0006/hidraw/hidraw5");
        let (port, folder) = usb_port(Path::new(&device));
        assert_eq!(port.as_deref(), Some("1-2.1"));
        assert_eq!(folder, Path::new(usb));
        let other = "/sys/devices/virtual/misc/uhid/0005:046D:B342.0009/hidraw/hidraw9";
        assert_eq!(usb_port(Path::new(other)).0, None);
    }
}
