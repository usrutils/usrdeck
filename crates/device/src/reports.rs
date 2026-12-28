// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a deck says about itself and what it sends, for people who help to find a problem. It never
//! has a serial number or a path in it.

use std::thread;

use elgato_streamdeck::info::{ELGATO_VENDOR_ID, Kind};

use crate::models;

/// One line for each HID device of the maker, also for models that nobody here knows.
pub fn devices() -> Result<Vec<String>, String> {
    let api = hidapi::HidApi::new().map_err(|error| error.to_string())?;
    let all = api.device_list();
    let mut lines: Vec<String> = all
        .filter(|device| device.vendor_id() == ELGATO_VENDOR_ID)
        .map(|device| {
            let (vendor, product) = (device.vendor_id(), device.product_id());
            let release = device.release_number();
            let model = Kind::from_vid_pid(vendor, product).map_or("not known", models::name);
            format!(
                "{vendor:04x}:{product:04x}, model {model}, calls itself {:?}, release {:x}.{:02x}, \
                 interface {}, usage {:04x}:{:04x}, {}",
                device.product_string().unwrap_or_default(),
                release >> 8,
                release & 0xff,
                device.interface_number(),
                device.usage_page(),
                device.usage(),
                if device.serial_number().is_some_and(|serial| !serial.is_empty()) {
                    "has a serial number"
                } else {
                    "has no serial number, so usrdeck cannot use it"
                },
            )
        })
        .collect();
    lines.sort();
    Ok(lines)
}

/// Calls back with every message of these devices as it comes, until the end of the program.
pub fn watch(report: impl Fn(&str) + Send + Clone + 'static) -> Result<(), String> {
    let api = hidapi::HidApi::new().map_err(|error| error.to_string())?;
    let all = api.device_list();
    for info in all.filter(|device| device.vendor_id() == ELGATO_VENDOR_ID) {
        let device = info.open_device(&api).map_err(|error| error.to_string())?;
        let (report, product) = (report.clone(), info.product_id());
        let read = move || {
            let mut buffer = [0; 1024];
            while let Ok(length) = device.read_timeout(&mut buffer, -1) {
                report(&format!("{product:04x} sent {}", words(&buffer[..length])));
            }
        };
        let thread = thread::Builder::new().name("reports".into()).spawn(read);
        thread.map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Most of a message is zeros, and those at the end only count.
fn words(bytes: &[u8]) -> String {
    let used = bytes.iter().rposition(|byte| *byte != 0);
    let used = used.map_or(0, |last| last + 1);
    let text: Vec<String> = bytes[..used]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{} and {} zeros", text.join(" "), bytes.len() - used)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeros_at_the_end_are_counted() {
        assert_eq!(words(&[1, 0, 0x24, 0, 0]), "01 00 24 and 2 zeros");
        assert_eq!(words(&[0, 0]), " and 2 zeros");
    }
}
