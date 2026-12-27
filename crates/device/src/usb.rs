// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Decks on USB, through the `elgato-streamdeck` crate.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use elgato_streamdeck::images::{ImageRect, convert_image_with_format};
use elgato_streamdeck::info::Kind;
use elgato_streamdeck::{DeviceStateUpdate, StreamDeck, StreamDeckError};
use image::{DynamicImage, RgbaImage};
use rustix::fs::{Access, access};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

use crate::holder::Holder;
use crate::{Deck, Listener, Signal, Source, hotplug};

/// The longest wait that the library knows. Input and unplugging end it at once.
const FOREVER: Duration = Duration::from_millis(i32::MAX as u64);

/// Finds decks that are plugged in.
#[derive(Default)]
pub struct Usb {
    /// With the name of the deck.
    holder: Option<(Holder, &'static str)>,
}

struct Found {
    kind: Kind,
    serial: String,
    path: PathBuf,
}

impl Source for Usb {
    fn open(&mut self, listener: Listener) -> Result<Option<Box<dyn Deck>>, String> {
        // Asked again and again while another program has the deck, so this is the short way.
        if let Some((holder, deck)) = &self.holder
            && holder.is_still_there()
        {
            return Err(held(deck, &holder.name));
        }
        self.holder = None;

        let api = elgato_streamdeck::new_hidapi()
            .map_err(|error| format!("Cannot look for decks: {error}"))?;
        let mut problem = None;
        for found in find(&api) {
            let name = name(found.kind);
            if access(&found.path, Access::READ_OK | Access::WRITE_OK).is_err() {
                problem = Some(format!(
                    "usrdeck may not use the {name}. Install the udev rule of usrdeck, then plug \
                     the deck in again."
                ));
                continue;
            }
            if let Some(holder) = Holder::find(&found.path) {
                problem = Some(held(name, &holder.name));
                self.holder = Some((holder, name));
                continue;
            }
            match UsbDeck::open(&api, &found, listener.clone()) {
                Ok(deck) => {
                    self.holder = None;
                    return Ok(Some(Box::new(deck)));
                }
                Err(error) => problem = Some(format!("Cannot open the {name}: {error}")),
            }
        }
        problem.map_or(Ok(None), Err)
    }

    fn watch(&mut self, changed: Box<dyn Fn() + Send>) {
        if let Err(error) = hotplug::watch(changed) {
            eprintln!("usrdeck: cannot watch for new decks: {error}");
        }
    }
}

fn held(deck: &str, program: &str) -> String {
    format!("{program} is using the {deck}. Quit it, and usrdeck takes over.")
}

/// Does not open anything. Sorted, so it is always the same deck that comes first.
fn find(api: &hidapi::HidApi) -> Vec<Found> {
    let mut found: Vec<Found> = api
        .device_list()
        .filter_map(|device| {
            Some(Found {
                kind: Kind::from_vid_pid(device.vendor_id(), device.product_id())?,
                serial: device.serial_number()?.to_owned(),
                path: PathBuf::from(device.path().to_str().ok()?),
            })
        })
        .collect();
    found.sort_by(|a, b| (&a.serial, &a.path).cmp(&(&b.serial, &b.path)));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Original | Kind::OriginalV2 => "Stream Deck",
        Kind::Mk2 | Kind::Mk2Scissor => "Stream Deck MK.2",
        Kind::Mk2Module | Kind::Mk2ModuleScissor => "Stream Deck Module 15",
        Kind::Mini | Kind::MiniMk2 | Kind::MiniDiscord => "Stream Deck Mini",
        Kind::MiniMk2Module => "Stream Deck Module 6",
        Kind::Xl | Kind::XlV2 => "Stream Deck XL",
        Kind::XlV2Module => "Stream Deck Module 32",
        Kind::Neo => "Stream Deck Neo",
        Kind::Pedal => "Stream Deck Pedal",
        Kind::Plus => "Stream Deck +",
        Kind::PlusXl => "Stream Deck + XL",
    }
}

fn info(kind: Kind, serial: &str) -> DeckInfo {
    let (rows, columns) = kind.key_layout();
    let size = kind.key_image_format().size.0 as u32;
    DeckInfo {
        id: serial.into(),
        name: name(kind).into(),
        columns,
        rows,
        // The pedal has no pictures, but the editor needs something to draw.
        key_size: if size == 0 { 72 } else { size },
        dials: kind.encoder_count(),
        touch_keys: 0,
        strip: match kind {
            Kind::Plus => Some((800, 100)),
            Kind::PlusXl => Some((1200, 100)),
            // The Neo has a small screen that is not for touching.
            _ => None,
        },
        simulated: false,
    }
}

struct UsbDeck {
    device: StreamDeck,
    info: DeckInfo,
    /// The whole strip, for decks that cannot take a part of it.
    strip: Option<RgbaImage>,
    is_open: Arc<AtomicBool>,
}

impl UsbDeck {
    /// Opens the deck twice, so that waiting for input never holds up a picture.
    fn open(api: &hidapi::HidApi, found: &Found, listener: Listener) -> Result<Self, String> {
        let open = || StreamDeck::connect(api, found.kind, &found.serial).map_err(words);
        let (device, input) = (open()?, open()?);
        let info = info(found.kind, &found.serial);
        let is_open = Arc::new(AtomicBool::new(true));
        let still_open = is_open.clone();
        thread::Builder::new()
            .name("deck-input".into())
            .spawn(move || read(input, &still_open, &listener))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            device,
            strip: match (found.kind, info.strip) {
                (Kind::PlusXl, Some((width, height))) => Some(RgbaImage::new(width, height)),
                _ => None,
            },
            info,
            is_open,
        })
    }
}

impl Drop for UsbDeck {
    fn drop(&mut self) {
        self.is_open.store(false, Ordering::Relaxed);
    }
}

fn read(device: StreamDeck, is_open: &AtomicBool, listener: &Listener) {
    #[allow(clippy::arc_with_non_send_sync)]
    let reader = Arc::new(device).get_reader();
    loop {
        let updates = reader.read(Some(FOREVER));
        // After an error while sending, the same deck may already be open again.
        if !is_open.load(Ordering::Relaxed) {
            return;
        }
        match updates {
            Ok(updates) => updates
                .into_iter()
                .filter_map(input)
                .for_each(|input| listener(Signal::Input(input))),
            // A message that the library does not know.
            Err(StreamDeckError::BadData) => {}
            Err(_) => return listener(Signal::Lost),
        }
    }
}

fn input(update: DeviceStateUpdate) -> Option<Input> {
    let place = |(x, y): (u16, u16)| (u32::from(x), u32::from(y));
    let tap = |x: u16, y: u16, long| Input::Tap {
        x: x.into(),
        y: y.into(),
        long,
    };
    Some(match update {
        DeviceStateUpdate::ButtonDown(key) => Input::KeyDown { key },
        DeviceStateUpdate::ButtonUp(key) => Input::KeyUp { key },
        DeviceStateUpdate::EncoderDown(dial) => Input::DialDown { dial },
        DeviceStateUpdate::EncoderUp(dial) => Input::DialUp { dial },
        DeviceStateUpdate::EncoderTwist(dial, steps) => Input::DialTurn {
            dial,
            steps: steps.into(),
        },
        DeviceStateUpdate::TouchScreenPress(x, y) => tap(x, y, false),
        DeviceStateUpdate::TouchScreenLongPress(x, y) => tap(x, y, true),
        DeviceStateUpdate::TouchScreenSwipe(from, to) => Input::Swipe {
            from: place(from),
            to: place(to),
        },
        DeviceStateUpdate::TouchPointDown(_) | DeviceStateUpdate::TouchPointUp(_) => return None,
    })
}

fn words(error: StreamDeckError) -> String {
    match error {
        StreamDeckError::HidError(error) => error.to_string(),
        error => error.to_string(),
    }
}

impl Deck for UsbDeck {
    fn info(&self) -> &DeckInfo {
        &self.info
    }

    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<(), String> {
        let kind = self.device.kind();
        if !kind.is_visual() {
            return Ok(());
        }
        let picture = DynamicImage::ImageRgba8(picture.clone());
        self.device.set_button_image(key, picture).map_err(words)?;
        self.device.flush().map_err(words)
    }

    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<(), String> {
        if let Some(strip) = &mut self.strip {
            image::imageops::replace(strip, picture, x.into(), 0);
            let format = self.device.kind().lcd_image_format().unwrap_or_default();
            let whole = DynamicImage::ImageRgba8(strip.clone());
            let data =
                convert_image_with_format(format, whole).map_err(|error| error.to_string())?;
            return self.device.write_lcd_fill(&data).map_err(words);
        }
        let part = ImageRect::from_image(DynamicImage::ImageRgba8(picture.clone()));
        self.device
            .write_lcd(x as u16, 0, &part.map_err(words)?)
            .map_err(words)
    }

    fn set_brightness(&mut self, percent: u8) -> Result<(), String> {
        self.device.set_brightness(percent.min(100)).map_err(words)
    }

    fn reset(&mut self) -> Result<(), String> {
        self.device.reset().map_err(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_stream_deck_plus() {
        let info = info(Kind::Plus, "A1");
        assert_eq!((info.columns, info.rows, info.key_size), (4, 2, 120));
        assert_eq!((info.dials, info.strip), (4, Some((800, 100))));
    }

    #[test]
    fn decks_with_keys_only_have_no_strip() {
        for (kind, columns, rows) in [
            (Kind::Mk2, 5, 3),
            (Kind::XlV2, 8, 4),
            (Kind::Mini, 3, 2),
            (Kind::Neo, 4, 2),
            (Kind::Pedal, 3, 1),
        ] {
            let info = info(kind, "A1");
            assert_eq!((info.columns, info.rows), (columns, rows), "{kind:?}");
            assert_eq!((info.dials, info.strip), (0, None), "{kind:?}");
            assert!(info.key_size > 0, "{kind:?}");
        }
    }

    /// Needs a deck. Looks at the system without opening it: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a deck"]
    fn lists_decks_without_opening_them() {
        let decks = find(&elgato_streamdeck::new_hidapi().unwrap());
        assert!(!decks.is_empty());
        for deck in decks {
            let holder = Holder::find(&deck.path).map(|holder| holder.name);
            println!("{} at {:?}, used by {holder:?}", name(deck.kind), deck.path);
        }
    }

    #[test]
    fn translates_input() {
        let swipe = DeviceStateUpdate::TouchScreenSwipe((700, 10), (20, 90));
        assert_eq!(
            input(swipe),
            Some(Input::Swipe {
                from: (700, 10),
                to: (20, 90)
            })
        );
        assert_eq!(
            input(DeviceStateUpdate::EncoderTwist(3, -2)),
            Some(Input::DialTurn { dial: 3, steps: -2 })
        );
        assert_eq!(
            input(DeviceStateUpdate::TouchScreenLongPress(5, 6)),
            Some(Input::Tap {
                x: 5,
                y: 6,
                long: true
            })
        );
    }
}
