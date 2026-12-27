// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Decks on USB, through the `elgato-streamdeck` crate.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use elgato_streamdeck::images::{ImageRect, convert_image_with_format};
use elgato_streamdeck::info::{ImageFormat, Kind};
use elgato_streamdeck::{DeviceStateUpdate, StreamDeck, StreamDeckError};
use image::{DynamicImage, RgbaImage};
use rustix::fs::{Access, access};
use usrdeck_core::deck::{Facts, Usb as UsbFacts};
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;

use crate::holder::Holder;
use crate::{Blocked, Deck, Listener, Signal, Source, hotplug, models};

/// The longest wait that the library knows. Input and unplugging end it at once.
const FOREVER: Duration = Duration::from_millis(i32::MAX as u64);
const DEVICES: &str = "/sys/class/hidraw";

/// Finds decks that are plugged in.
#[derive(Default)]
pub struct Usb {
    /// Set when all decks but these are open, which are used by other programs.
    held: Option<Held>,
}

struct Held {
    decks: Vec<(Holder, Blocked)>,
    /// All other decks that are plugged in.
    others: Vec<String>,
    devices: Vec<String>,
}

struct Plugged {
    info: DeckInfo,
    kind: Kind,
    path: PathBuf,
    facts: UsbFacts,
}

impl Source for Usb {
    fn open(&mut self, open: &[String], listener: &dyn Fn(&str) -> Listener) -> crate::Found {
        let mut found = crate::Found::default();
        let devices = devices();
        // Asked again and again while another program has a deck, so this is the short way.
        if let Some(held) = &self.held
            && held.devices == devices
            && held.decks.iter().all(|(holder, _)| holder.is_still_there())
            && held.others.iter().all(|deck| open.contains(deck))
        {
            found.blocked = held.decks.iter().map(|(_, deck)| deck.clone()).collect();
            return found;
        }
        self.held = None;

        let api = match elgato_streamdeck::new_hidapi() {
            Ok(api) => api,
            Err(error) => {
                found.blocked.push(Blocked {
                    deck: None,
                    problem: format!("Cannot look for decks: {error}"),
                });
                return found;
            }
        };
        let mut held = Held {
            decks: Vec::new(),
            others: Vec::new(),
            devices,
        };
        let mut has_other_problem = false;
        for plugged in find(&api) {
            let info = plugged.info.clone();
            let name = &info.name;
            if open.contains(&info.id) {
                held.others.push(info.id);
                continue;
            }
            let problem = if access(&plugged.path, Access::READ_OK | Access::WRITE_OK).is_err() {
                format!(
                    "usrdeck may not use the {name}. Install the udev rule of usrdeck, then plug \
                     the deck in again."
                )
            } else if let Some(holder) = Holder::find(&plugged.path) {
                let problem = format!(
                    "{} is using the {name}. Quit it, and usrdeck takes over.",
                    holder.name
                );
                let blocked = Blocked {
                    deck: Some(info),
                    problem,
                };
                found.blocked.push(blocked.clone());
                held.decks.push((holder, blocked));
                continue;
            } else {
                match UsbDeck::open(&api, plugged, listener(&info.id)) {
                    Ok(deck) => {
                        found.decks.push(Box::new(deck));
                        held.others.push(info.id);
                        continue;
                    }
                    Err(error) => format!("Cannot open the {name}: {error}"),
                }
            };
            has_other_problem = true;
            found.blocked.push(Blocked {
                deck: Some(info),
                problem,
            });
        }
        if !held.decks.is_empty() && !has_other_problem {
            self.held = Some(held);
        }
        found
    }

    fn watch(&mut self, changed: Box<dyn Fn() + Send>) {
        if let Err(error) = hotplug::watch(changed) {
            eprintln!("usrdeck: cannot watch for new decks: {error}");
        }
    }
}

/// The names of all HID devices.
fn devices() -> Vec<String> {
    let entries = fs::read_dir(DEVICES).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// Does not open anything. Sorted, so it is always the same deck that comes first.
fn find(api: &hidapi::HidApi) -> Vec<Plugged> {
    let mut found: Vec<Plugged> = api
        .device_list()
        .filter_map(|device| {
            let kind = Kind::from_vid_pid(device.vendor_id(), device.product_id())?;
            let path = PathBuf::from(device.path().to_str().ok()?);
            Some(Plugged {
                info: models::info(kind, device.serial_number()?),
                kind,
                facts: facts(device, &path),
                path,
            })
        })
        .collect();
    found.sort_by(|a, b| (&a.info.id, &a.path).cmp(&(&b.info.id, &b.path)));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn facts(device: &hidapi::DeviceInfo, path: &Path) -> UsbFacts {
    let release = device.release_number();
    let (port, speed) = path
        .file_name()
        .and_then(|name| fs::canonicalize(Path::new(DEVICES).join(name)).ok())
        .map(|place| usb_port(&place))
        .unwrap_or_default();
    UsbFacts {
        vendor: device.vendor_id(),
        product: device.product_id(),
        manufacturer: device.manufacturer_string().unwrap_or_default().into(),
        name: device.product_string().unwrap_or_default().into(),
        // Each digit has four bits.
        release: format!("{:x}.{:02x}", release >> 8, release & 0xff),
        speed: port.as_ref().and_then(|_| {
            let speed = fs::read_to_string(speed.join("speed")).ok()?;
            speed.trim().parse().ok()
        }),
        port,
        device: path.display().to_string(),
        interface: device.interface_number(),
        usage_page: device.usage_page(),
        usage: device.usage(),
    }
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

struct UsbDeck {
    device: StreamDeck,
    info: DeckInfo,
    facts: Facts,
    /// The whole strip of the Neo, which cannot take a part of it.
    strip: Option<RgbaImage>,
    is_open: Arc<AtomicBool>,
}

impl UsbDeck {
    /// Opens the deck twice, so that waiting for input never holds up a picture.
    fn open(api: &hidapi::HidApi, plugged: Plugged, listener: Listener) -> Result<Self, String> {
        let Plugged {
            info, kind, facts, ..
        } = plugged;
        let open = || StreamDeck::connect(api, kind, &info.id).map_err(words);
        let (device, input) = (open()?, open()?);
        let is_open = Arc::new(AtomicBool::new(true));
        let still_open = is_open.clone();
        thread::Builder::new()
            .name("deck-input".into())
            .spawn(move || read(input, &still_open, &listener))
            .map_err(|error| error.to_string())?;
        let key_size = (info.key_size, info.key_size);
        let strip_format = info.strip.and_then(|size| {
            let format = models::strip_format(kind, size)?;
            models::describe(format, size)
        });
        Ok(Self {
            facts: Facts {
                firmware: device
                    .firmware_version()
                    .ok()
                    .map(|version| version.trim().to_owned()),
                usb: Some(facts),
                key_format: models::describe(models::key_format(kind), key_size),
                strip_format,
                connected: None,
            },
            device,
            strip: match (kind, info.strip) {
                (Kind::Neo, Some((width, height))) => Some(RgbaImage::new(width, height)),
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
    let keys = device.kind().key_count();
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
                .map(|update| input(update, keys))
                .for_each(|input| listener(Signal::Input(input))),
            // A message that the library does not know.
            Err(StreamDeckError::BadData) => {}
            Err(_) => return listener(Signal::Lost),
        }
    }
}

/// `keys` is how many keys have a screen. The touch keys come after them.
fn input(update: DeviceStateUpdate, keys: u8) -> Input {
    let place = |(x, y): (u16, u16)| (u32::from(x), u32::from(y));
    let tap = |x: u16, y: u16, long| Input::Tap {
        x: x.into(),
        y: y.into(),
        long,
    };
    match update {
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
        DeviceStateUpdate::TouchPointDown(key) => Input::KeyDown { key: keys + key },
        DeviceStateUpdate::TouchPointUp(key) => Input::KeyUp { key: keys + key },
    }
}

/// The picture as the deck wants it.
fn encode(format: ImageFormat, picture: &RgbaImage) -> Result<Vec<u8>, String> {
    let picture = DynamicImage::ImageRgba8(picture.clone());
    convert_image_with_format(format, picture).map_err(|error| error.to_string())
}

/// The color of a picture as a light: the average, as bright as it gets. Black stays off.
fn light(picture: &RgbaImage) -> [u8; 3] {
    let mut sum = [0_u64; 3];
    for pixel in picture.pixels() {
        for (sum, channel) in sum.iter_mut().zip(pixel.0) {
            *sum += u64::from(channel);
        }
    }
    let most = sum.into_iter().max().unwrap_or_default();
    // Less than one step of brightness is nothing.
    if most < u64::from(picture.width()) * u64::from(picture.height()) {
        return [0; 3];
    }
    sum.map(|sum| (sum * 255 / most) as u8)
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

    fn facts(&self) -> Facts {
        self.facts.clone()
    }

    fn set_key(&mut self, key: u8, picture: &RgbaImage) -> Result<usize, String> {
        let kind = self.device.kind();
        if let Some(touch_key) = key.checked_sub(kind.key_count()) {
            let color = light(picture);
            let [red, green, blue] = color;
            self.device
                .set_touchpoint_color(touch_key, red, green, blue)
                .map_err(words)?;
            return Ok(color.len());
        }
        if !kind.is_visual() {
            return Ok(0);
        }
        let data = encode(models::key_format(kind), picture)?;
        self.device.write_image(key, &data).map_err(words)?;
        self.device.flush().map_err(words)?;
        Ok(data.len())
    }

    fn set_strip(&mut self, x: u32, picture: &RgbaImage) -> Result<usize, String> {
        let kind = self.device.kind();
        let picture = if let Some(strip) = &mut self.strip {
            image::imageops::replace(strip, picture, x.into(), 0);
            strip
        } else {
            picture
        };
        let (width, height) = picture.dimensions();
        let Some(format) = models::strip_format(kind, (width, height)) else {
            return Ok(0);
        };
        let data = encode(format, picture)?;
        let size = data.len();
        if self.strip.is_some() {
            self.device.write_lcd_fill(&data).map_err(words)?;
            return Ok(size);
        }
        // Where it goes is said without turning, also on the + XL, where the picture is turned:
        // https://docs.elgato.com/streamdeck/hid/stream-deck-plus-xl
        let part = ImageRect {
            w: width as u16,
            h: height as u16,
            data,
        };
        self.device.write_lcd(x as u16, 0, &part).map_err(words)?;
        Ok(size)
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
    fn finds_the_port() {
        let usb = "/sys/devices/pci0000:00/0000:03:00.0/usb1/1-2/1-2.1";
        let device = format!("{usb}/1-2.1:1.0/0003:0FD9:0084.0006/hidraw/hidraw5");
        let (port, folder) = usb_port(Path::new(&device));
        assert_eq!(port.as_deref(), Some("1-2.1"));
        assert_eq!(folder, Path::new(usb));
        let other = "/sys/devices/virtual/misc/uhid/0005:046D:B342.0009/hidraw/hidraw9";
        assert_eq!(usb_port(Path::new(other)).0, None);
    }

    #[test]
    fn touch_keys_light_up_in_the_color_of_the_picture() {
        let mut picture = RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 0, 255]));
        assert_eq!(light(&picture), [0; 3]);
        // A small icon on black is as bright as a whole key.
        for x in 0..5 {
            picture.put_pixel(x, 5, image::Rgba([200, 100, 0, 255]));
        }
        assert_eq!(light(&picture), [255, 127, 0]);
    }

    /// Red on the left and blue on the right, in the turned picture of the + XL.
    #[test]
    fn the_strip_of_the_xl_is_turned_to_the_left() {
        let picture = RgbaImage::from_fn(200, 100, |x, _| {
            image::Rgba(if x < 100 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            })
        });
        let format = models::strip_format(Kind::PlusXl, (200, 100)).unwrap();
        let data = encode(format, &picture).unwrap();
        let turned = image::load_from_memory(&data).unwrap().into_rgb8();
        assert_eq!(turned.dimensions(), (100, 200));
        // Counterclockwise, so the left side is at the bottom.
        assert!(turned.get_pixel(50, 190)[0] > 200);
        assert!(turned.get_pixel(50, 10)[2] > 200);
    }

    /// Needs a deck. Looks at the system without opening it: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a deck"]
    fn lists_decks_without_opening_them() {
        let decks = find(&elgato_streamdeck::new_hidapi().unwrap());
        assert!(!decks.is_empty());
        for deck in decks {
            let holder = Holder::find(&deck.path).map(|holder| holder.name);
            println!("{} at {:?}, used by {holder:?}", deck.info.name, deck.path);
        }
    }

    #[test]
    fn translates_input() {
        let swipe = DeviceStateUpdate::TouchScreenSwipe((700, 10), (20, 90));
        assert_eq!(
            input(swipe, 8),
            Input::Swipe {
                from: (700, 10),
                to: (20, 90)
            }
        );
        assert_eq!(
            input(DeviceStateUpdate::EncoderTwist(3, -2), 8),
            Input::DialTurn { dial: 3, steps: -2 }
        );
        assert_eq!(
            input(DeviceStateUpdate::TouchScreenLongPress(5, 6), 8),
            Input::Tap {
                x: 5,
                y: 6,
                long: true
            }
        );
        // The second touch key of the Neo.
        assert_eq!(
            input(DeviceStateUpdate::TouchPointDown(1), 8),
            Input::KeyDown { key: 9 }
        );
    }
}
