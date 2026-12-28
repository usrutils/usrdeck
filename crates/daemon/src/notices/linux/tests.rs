// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! On a bus of their own, with a sender and a service that are not real.

use std::io::{BufRead, BufReader};
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};

use zbus::{Variant, interface};

use super::*;

const LONG: Duration = Duration::from_secs(10);

struct Bus(Child, String);

impl Bus {
    /// None: this computer has no dbus-daemon.
    fn start() -> Option<Self> {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        let mut address = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        Some(Self(child, address.trim().to_owned()))
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Clone, Default)]
struct Service {
    count: Arc<AtomicU32>,
    is_quiet: Arc<AtomicBool>,
}

#[interface(name = "org.freedesktop.Notifications")]
impl Service {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app: String,
        _replaces: u32,
        _icon: String,
        _title: String,
        _text: String,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedVariant>,
        _time: i32,
    ) -> u32 {
        self.count.fetch_add(1, Ordering::Relaxed) + 1
    }

    #[zbus(property)]
    fn inhibited(&self) -> bool {
        self.is_quiet.load(Ordering::Relaxed)
    }
}

/// In a thread of its own, because the test waits in ways that would hold it up.
struct Desktop(Option<(Sender<()>, std::thread::JoinHandle<()>)>);

impl Desktop {
    fn start(address: &str, service: Service) -> Self {
        let (stop, stopped) = async_channel::bounded(1);
        let (tell, ready) = mpsc::channel();
        let address = address.to_owned();
        let work = move || {
            zbus::block_on(async {
                let bus = Builder::address(address.as_str()).name(SERVICE);
                let bus = bus.serve_at(PATH, service).build().await.unwrap();
                tell.send(()).unwrap();
                let _ = stopped.recv().await;
                drop(bus);
            });
        };
        let thread = std::thread::spawn(work);
        ready.recv_timeout(LONG).unwrap();
        Self(Some((stop, thread)))
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some((stop, thread)) = self.0.take() {
            drop(stop);
            let _ = thread.join();
        }
    }
}

async fn send(bus: &Connection, title: &str, icon: &str, hints: HashMap<&str, Variant<'_>>) -> u32 {
    let actions: Vec<String> = Vec::new();
    let body = (
        "Chat",
        0u32,
        icon,
        title,
        "<b>Hi</b>",
        actions,
        hints,
        -1i32,
    );
    let reply = bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &body);
    reply.await.unwrap().body().deserialize().unwrap()
}

#[test]
fn it_reads_along_and_the_service_still_answers() {
    let Some(bus) = Bus::start() else {
        eprintln!("skipped, there is no dbus-daemon");
        return;
    };
    let folder = crate::testing::Folder::new();
    let file = folder.0.join("a cat.png");
    RgbaImage::from_pixel(300, 150, image::Rgba([1, 2, 3, 255]))
        .save(&file)
        .unwrap();
    let (tell, heard) = mpsc::channel();
    let service = Service::default();
    let desktop = Desktop::start(&bus.1, service.clone());
    zbus::block_on(async {
        let sender = connect(Some(&bus.1)).await.unwrap();
        let listener = Listener::start_on(Some(bus.1.clone()), move |notice| {
            let _ = tell.send(notice);
        });
        let listener = listener.unwrap();
        // It takes a moment until it listens.
        let start = Instant::now();
        let first = loop {
            send(&sender, "first", "", HashMap::new()).await;
            match heard.recv_timeout(Duration::from_millis(150)) {
                Ok(notice) => break notice,
                Err(_) => assert!(start.elapsed() < LONG),
            }
        };
        assert_eq!(
            (&*first.app, &*first.title, &*first.text),
            ("Chat", "first", "Hi")
        );
        assert!(first.picture.is_none() && !first.is_urgent && !first.is_update);
        std::thread::sleep(Duration::from_millis(1100));
        // The ones that came late.
        heard.try_iter().for_each(drop);

        // The answer comes from the service, and only it gets the call.
        let before = service.count.load(Ordering::Relaxed);
        let data = (1, 2, 4, false, 8, 3, vec![9u8, 8, 7, 0, 6, 5, 4]);
        let hints = HashMap::from([
            ("urgency", Variant::from(2u8)),
            ("image-data", Variant::from(data)),
        ]);
        assert_eq!(send(&sender, "urgent", "", hints).await, before + 1);
        let urgent = heard.recv_timeout(LONG).unwrap();
        assert!(urgent.is_urgent);
        let picture = urgent.picture.unwrap();
        assert_eq!(picture.as_raw()[..], [9, 8, 7, 255, 6, 5, 4, 255]);

        let icon = format!("file://{}", file.display()).replace(' ', "%20");
        send(&sender, "cat", &icon, HashMap::new()).await;
        let cat = heard.recv_timeout(LONG).unwrap();
        assert_eq!(cat.picture.unwrap().dimensions(), (100, 50));

        // Do not disturb.
        service.is_quiet.store(true, Ordering::Relaxed);
        send(&sender, "quiet", "", HashMap::new()).await;
        service.is_quiet.store(true, Ordering::Relaxed);
        let nothing = heard.recv_timeout(Duration::from_millis(500));
        assert_eq!(nothing, Err(RecvTimeoutError::Timeout));
        service.is_quiet.store(false, Ordering::Relaxed);

        // After the end nobody listens any more.
        drop(listener);
        let gone = heard.recv_timeout(LONG);
        assert_eq!(gone, Err(RecvTimeoutError::Disconnected));
        send(&sender, "late", "", HashMap::new()).await;
        drop(desktop);
    });
}

#[test]
fn wrong_pictures_are_left_out() {
    let picture = |data: (i32, i32, i32, bool, i32, i32, Vec<u8>)| {
        pixels(Variant::from(data).try_into().unwrap())
    };
    assert!(picture((2, 1, 8, true, 8, 4, vec![0; 8])).is_some());
    for (width, height, row, has_alpha, bits, colors, bytes) in [
        (2, 1, 8, true, 8, 4, 7),
        (2, 1, 7, true, 8, 4, 8),
        (0, 1, 8, true, 8, 4, 8),
        (-1, 1, 8, true, 8, 4, 8),
        (i32::MAX, i32::MAX, i32::MAX, true, 8, 4, 8),
        (2, 1, 8, false, 8, 4, 8),
        (2, 1, 8, true, 16, 4, 8),
    ] {
        let data = (width, height, row, has_alpha, bits, colors, vec![0; bytes]);
        assert!(picture(data).is_none());
    }
    assert_eq!(percent("/a%20b%zz%"), "/a b%zz%");
    assert_eq!(file("file://host"), None);
}
