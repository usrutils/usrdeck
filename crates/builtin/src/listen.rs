// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Listens to what the computer plays, for the equalizer. It never opens a microphone, and it
//! changes nothing about other streams. The sound only becomes a few heights in memory, nothing
//! of it is saved, sent or logged. Without anybody who shows it, or while nothing plays, there
//! is no recording.

use std::collections::BTreeMap;
use std::io::{BufReader, Cursor, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use pulseaudio::protocol::{
    self, ChannelMap, Command, CreateRecordStreamReply, Prop, Props, ProtocolError,
    RecordStreamParams, SampleFormat, SampleSpec, ServerInfo, SinkInfo, SinkInputInfo,
    SubscriptionEventFacility, SubscriptionMask, TagStructRead, TagStructReader,
};

use crate::audio::{AGAIN, LONGEST, VERSION, app_name, greet, lock, property};
use crate::spectrum::{Bands, Spectrum};
use crate::worker::spawn;

/// Quieter than this is silence.
const SILENCE: f32 = 0.000_1;
/// A stream that sends nothing for this long is quiet.
const LATE: Duration = Duration::from_millis(150);
/// Several items that draw at the same time share one calculation.
const SHARED: Duration = Duration::from_millis(12);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Everything that goes to the default output.
    Output,
    /// Only one app, by its name or the name of its program.
    App(String),
}

type Wake = Box<dyn Fn() + Send>;

struct State {
    socket: Option<UnixStream>,
    stopped: bool,
    spectrum: Spectrum,
    /// When the bars were calculated.
    stepped: Instant,
    /// When something was heard.
    heard: Option<Instant>,
    /// Nobody draws, until something is heard.
    rests: bool,
    wakes: Vec<(u64, Wake)>,
    last: u64,
}

struct Handle(Arc<Mutex<State>>);

impl Drop for Handle {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.stopped = true;
        if let Some(socket) = state.socket.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

/// Everybody who listens to the same source shares one recording. It ends with the last `Ear`.
pub struct Ear {
    handle: Arc<Handle>,
    number: u64,
}

impl Drop for Ear {
    fn drop(&mut self) {
        let mut state = lock(&self.handle.0);
        state.wakes.retain(|(number, _)| *number != self.number);
    }
}

static HANDLES: Mutex<Vec<(Source, Weak<Handle>)>> = Mutex::new(Vec::new());

/// `wake` is called when it gets loud after `bands` returned None.
pub fn start(source: &Source, wake: impl Fn() + Send + 'static) -> Ear {
    let open = || UnixStream::connect(pulseaudio::socket_path_from_env()?).ok();
    let mut handles = lock(&HANDLES);
    handles.retain(|(_, handle)| handle.strong_count() > 0);
    let known = handles.iter().find(|(known, _)| known == source);
    let handle = known.and_then(|(_, handle)| handle.upgrade());
    let handle = handle.unwrap_or_else(|| {
        let handle = Arc::new(start_with(source.clone(), open));
        handles.push((source.clone(), Arc::downgrade(&handle)));
        handle
    });
    Ear::new(handle, wake)
}

fn start_with(source: Source, open: impl Fn() -> Option<UnixStream> + Send + 'static) -> Handle {
    let state = Arc::new(Mutex::new(State {
        socket: None,
        stopped: false,
        spectrum: Spectrum::new(48_000),
        stepped: Instant::now(),
        heard: None,
        rests: true,
        wakes: Vec::new(),
        last: 0,
    }));
    let handle = Handle(state.clone());
    spawn("ear", move || {
        loop {
            if let Some(socket) = open() {
                // The end of the connection is no news, the next one comes soon.
                let _ = listen(socket, &source, &state);
            }
            if lock(&state).stopped {
                return;
            }
            lock(&state).socket = None;
            std::thread::sleep(AGAIN);
            if lock(&state).stopped {
                return;
            }
        }
    });
    handle
}

impl Ear {
    fn new(handle: Arc<Handle>, wake: impl Fn() + Send + 'static) -> Self {
        let mut state = lock(&handle.0);
        state.last += 1;
        let number = state.last;
        state.wakes.push((number, Box::new(wake)));
        // The others draw already, and this one starts by itself.
        drop(state);
        Self { handle, number }
    }

    /// The heights of the bars, from 0 to 1. None when it is quiet and all are down.
    pub fn bands(&self, now: Instant) -> Option<Bands> {
        let mut state = lock(&self.handle.0);
        let passed = now.saturating_duration_since(state.stepped);
        if passed >= SHARED {
            let heard = state.heard;
            let is_loud = heard.is_some_and(|heard| now.saturating_duration_since(heard) < LATE);
            state.spectrum.step(passed, is_loud);
            state.stepped = now;
            state.rests = !is_loud && state.spectrum.bands.iter().all(|band| *band <= 0.0);
        }
        (!state.rests).then_some(state.spectrum.bands)
    }
}

fn hear(state: &Mutex<State>, data: &[u8]) {
    let samples = data
        .as_chunks()
        .0
        .iter()
        .map(|four| f32::from_le_bytes(*four));
    let mut state = lock(state);
    state.spectrum.push(samples.clone());
    if !samples.into_iter().any(|sample| sample.abs() > SILENCE) {
        return;
    }
    let now = Instant::now();
    state.heard = Some(now);
    if state.rests {
        state.rests = false;
        // Not the whole time of the silence.
        state.stepped = now;
        state.wakes.iter().for_each(|(_, wake)| wake());
    }
}

/// The numbers of the requests, to know the answers.
const SERVER: u32 = 10;
const SINKS: u32 = 11;
const STREAMS: u32 = 12;
const SUBSCRIBE: u32 = 13;
const CREATE: u32 = 14;
const DELETE: u32 = 15;
const ALL: [u32; 3] = [SERVER, SINKS, STREAMS];

/// What to record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Aim {
    /// The copy of what goes to an output.
    monitor: u32,
    /// Only this stream of it.
    stream: Option<u32>,
    rate: u32,
}

#[derive(Default)]
struct Server {
    info: ServerInfo,
    sinks: Vec<SinkInfo>,
    streams: Vec<SinkInputInfo>,
}

impl Server {
    /// None when there is nothing to hear.
    fn aim(&self, source: &Source) -> Option<Aim> {
        let plays = |stream: &&SinkInputInfo| !stream.corked && app_name(&stream.props).is_some();
        let mut streams = self.streams.iter().filter(plays);
        let (sink, stream) = match source {
            Source::Output => {
                streams.next()?;
                let name = self.info.default_sink_name.as_ref()?;
                (self.sinks.iter().find(|sink| sink.name == *name)?, None)
            }
            Source::App(app) => {
                let stream = streams.find(|stream| is_app(&stream.props, app))?;
                let is_its = |sink: &&SinkInfo| sink.index == stream.sink_index;
                (self.sinks.iter().find(is_its)?, Some(stream.index))
            }
        };
        Some(Aim {
            monitor: sink.monitor_source_index?,
            stream,
            rate: sink.sample_spec.sample_rate.clamp(8000, 192_000),
        })
    }
}

/// The name that a player has on the session bus is often the one of its program.
fn is_app(props: &Props, app: &str) -> bool {
    let app = app.to_lowercase();
    let names = [
        c"application.name",
        c"application.process.binary",
        c"application.id",
    ];
    let mut names = names.into_iter().filter_map(|name| property(props, name));
    names.any(|name| {
        let name = name.to_lowercase();
        name == app || name.split(' ').next() == Some(&app) || name.ends_with(&format!(".{app}"))
    })
}

/// Asks for a copy of what plays. If it goes away, the recording has to end and not move to
/// something else, which could be a microphone.
fn request(aim: Aim) -> Command {
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Visualizer");
    for (key, value) in [
        (c"stream.capture.sink", &b"true\0"[..]),
        (c"node.dont-fallback", b"true\0"),
        (c"node.dont-reconnect", b"true\0"),
        (c"node.dont-move", b"true\0"),
        // Does not keep a device awake.
        (c"node.passive", b"true\0"),
        // Not remembered by the session manager.
        (c"state.restore-target", b"false\0"),
        (c"state.restore-props", b"false\0"),
    ] {
        props.set_bytes(key, value);
    }
    let mut params = RecordStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::Float32Le,
            channels: 1,
            sample_rate: aim.rate,
        },
        channel_map: ChannelMap::mono(),
        source_index: Some(aim.monitor),
        direct_on_input_index: aim.stream,
        props,
        ..RecordStreamParams::default()
    };
    params.buffer_attr.max_length = u32::MAX;
    // About 40 pieces a second, each of 4 bytes for a sample.
    params.buffer_attr.fragment_size = aim.rate / 40 * 4;
    params.flags.no_move = true;
    params.flags.no_inhibit_auto_suspend = true;
    params.flags.adjust_latency = true;
    Command::CreateRecordStream(params)
}

/// The recording that was asked for, and its channel once it is there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Recording {
    #[default]
    None,
    Asked(Aim),
    Runs(Aim, u32),
}

fn listen(
    mut socket: UnixStream,
    source: &Source,
    state: &Mutex<State>,
) -> Result<(), ProtocolError> {
    let mut reader = BufReader::new(socket.try_clone()?);
    greet(&mut socket, &mut reader)?;
    {
        let mut state = lock(state);
        if state.stopped {
            return Ok(());
        }
        state.socket = Some(socket.try_clone()?);
    }
    let mut send = |number: u32, command: &Command| {
        protocol::write_command_message(&mut socket, number, command, VERSION)
    };
    let question = |what: u32| match what {
        SERVER => Command::GetServerInfo,
        SINKS => Command::GetSinkInfoList,
        _ => Command::GetSinkInputInfoList,
    };
    let mask = SubscriptionMask::SINK | SubscriptionMask::SINK_INPUT | SubscriptionMask::SERVER;
    send(SUBSCRIBE, &Command::Subscribe(mask))?;
    // True when it changed again while the answer is on its way.
    let mut waiting: BTreeMap<u32, bool> = BTreeMap::new();
    for what in ALL {
        send(what, &question(what))?;
        waiting.insert(what, false);
    }
    let mut server = Server::default();
    let mut recording = Recording::None;
    // The server does not want this one, so it is not asked again.
    let mut refused: Option<Aim> = None;
    let mut body = Vec::new();
    loop {
        let head = protocol::read_descriptor(&mut reader)?;
        if head.length > LONGEST {
            return Err(ProtocolError::Invalid("too long".into()));
        }
        body.resize(head.length as usize, 0);
        reader.read_exact(&mut body)?;
        if head.channel != u32::MAX {
            if matches!(recording, Recording::Runs(_, channel) if channel == head.channel) {
                hear(state, &body);
            }
            continue;
        }
        let mut body = Cursor::new(&body[..]);
        let (number, command) = Command::read_tag_prefixed(&mut body, VERSION)?;
        let mut rest = TagStructReader::new(&mut body, VERSION);
        match command {
            Command::Reply => match number {
                SERVER => server.info = ServerInfo::read(&mut rest, VERSION)?,
                SINKS => server.sinks = Vec::read(&mut rest, VERSION)?,
                STREAMS => server.streams = Vec::read(&mut rest, VERSION)?,
                CREATE => {
                    let reply = CreateRecordStreamReply::read(&mut rest, VERSION)?;
                    if let Recording::Asked(aim) = recording {
                        recording = Recording::Runs(aim, reply.channel);
                        let mut state = lock(state);
                        let bands = state.spectrum.bands;
                        state.spectrum = Spectrum::new(reply.sample_spec.sample_rate);
                        state.spectrum.bands = bands;
                    }
                }
                _ => continue,
            },
            Command::Error(_) if number == CREATE => {
                if let Recording::Asked(aim) = recording {
                    refused = Some(aim);
                }
                recording = Recording::None;
            }
            Command::RecordStreamKilled(_) | Command::RecordStreamMoved(_) => {
                // Whatever it would record now, nobody asked for it.
                if let Recording::Runs(aim, channel) = recording {
                    refused = Some(aim);
                    send(DELETE, &Command::DeleteRecordStream(channel))?;
                }
                recording = Recording::None;
            }
            Command::SubscribeEvent(event) => {
                let what = match event.event_facility {
                    SubscriptionEventFacility::Server => SERVER,
                    SubscriptionEventFacility::Sink => SINKS,
                    SubscriptionEventFacility::SinkInput => STREAMS,
                    _ => continue,
                };
                if let Some(again) = waiting.get_mut(&what) {
                    *again = true;
                } else {
                    send(what, &question(what))?;
                    waiting.insert(what, false);
                }
                continue;
            }
            _ => continue,
        }
        if waiting.remove(&number) == Some(true) {
            send(number, &question(number))?;
            waiting.insert(number, false);
        }
        if ALL.iter().any(|what| waiting.contains_key(what)) {
            continue;
        }
        let aim = server.aim(source);
        if refused != aim {
            refused = None;
        }
        let aim = aim.filter(|aim| refused != Some(*aim));
        match recording {
            Recording::Asked(_) => {}
            Recording::Runs(now, _) if aim == Some(now) => {}
            Recording::Runs(_, channel) => {
                send(DELETE, &Command::DeleteRecordStream(channel))?;
                recording = Recording::None;
            }
            Recording::None => {}
        }
        if let (Recording::None, Some(aim)) = (recording, aim) {
            send(CREATE, &request(aim))?;
            recording = Recording::Asked(aim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::sync::mpsc::channel;

    fn stream(index: u32, app: &CStr, corked: bool, group: bool) -> SinkInputInfo {
        let mut props = Props::new();
        props.set(Prop::ApplicationName, app);
        if group {
            props.set_bytes(c"node.link-group", b"loopback\0");
        }
        SinkInputInfo {
            index,
            sink_index: 7,
            corked,
            props,
            ..SinkInputInfo::default()
        }
    }

    fn server(streams: Vec<SinkInputInfo>) -> Server {
        let mut sink = SinkInfo::new_dummy(7);
        sink.name = c"speakers".into();
        sink.monitor_source_index = Some(8);
        sink.sample_spec.sample_rate = 48_000;
        let info = ServerInfo {
            default_sink_name: Some(CString::from(c"speakers")),
            ..ServerInfo::default()
        };
        Server {
            info,
            sinks: vec![sink],
            streams,
        }
    }

    #[test]
    fn it_records_only_what_plays() {
        let spotify = Source::App("spotify".into());
        let aim = |server: &Server, source: &Source| {
            let aim = server.aim(source)?;
            Some((aim.monitor, aim.stream))
        };
        let all = server(vec![
            stream(1, c"Firefox", false, false),
            stream(2, c"Spotify", false, false),
        ]);
        assert_eq!(aim(&all, &spotify), Some((8, Some(2))));
        assert_eq!(aim(&all, &Source::Output), Some((8, None)));
        assert_eq!(aim(&all, &Source::App("vlc".into())), None);
        // Paused, and only connections between devices.
        let quiet = server(vec![
            stream(2, c"Spotify", true, false),
            stream(3, c"Mixer", false, true),
        ]);
        assert_eq!(aim(&quiet, &spotify), None);
        assert_eq!(aim(&quiet, &Source::Output), None);
    }

    #[test]
    fn it_never_falls_back_to_a_microphone() {
        let aim = Aim {
            monitor: 8,
            stream: None,
            rate: 48_000,
        };
        let Command::CreateRecordStream(params) = request(aim) else {
            panic!("no recording");
        };
        assert!(params.flags.no_move && params.source_name.is_none());
        assert_eq!(params.source_index, Some(8));
        for key in [
            c"stream.capture.sink",
            c"node.dont-fallback",
            c"node.dont-reconnect",
        ] {
            assert_eq!(property(&params.props, key).as_deref(), Some("true"));
        }
    }

    #[test]
    fn sound_wakes_those_who_show_it() {
        let handle = Arc::new(start_with(Source::Output, || None));
        let (sender, inbox) = channel();
        let ear = Ear::new(handle.clone(), move || {
            let _ = sender.send(());
        });
        assert_eq!(ear.bands(Instant::now()), None);
        let loud: Vec<u8> = (0..4096)
            .flat_map(|at: i32| ((at as f32 * 0.1).sin() * 0.5).to_le_bytes())
            .collect();
        hear(&handle.0, &[0; 400]);
        assert!(inbox.try_recv().is_err());
        hear(&handle.0, &loud);
        hear(&handle.0, &loud);
        assert_eq!(inbox.try_iter().count(), 1);
        let now = Instant::now();
        let bands = ear.bands(now + Duration::from_millis(40)).unwrap();
        assert!(bands.iter().any(|band| *band > 0.5));
        // Without more sound they fall, and then it rests until the next sound.
        let mut frames = 1;
        while ear
            .bands(now + Duration::from_millis(40 * frames))
            .is_some()
        {
            frames += 1;
            assert!(frames < 40);
        }
        hear(&handle.0, &loud);
        assert_eq!(inbox.try_iter().count(), 1);
        drop(ear);
        assert!(lock(&handle.0).wakes.is_empty());
    }

    /// With real sound: `USRDECK_EAR=pw-play cargo test hears_an_app -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a program that plays something"]
    fn hears_an_app() {
        let app = std::env::var("USRDECK_EAR").unwrap_or_default();
        let source = if app.is_empty() {
            Source::Output
        } else {
            Source::App(app)
        };
        let ear = start(&source, || {});
        let mut most = 0.0;
        let mut loud = 0;
        for _ in 0..75 {
            std::thread::sleep(Duration::from_millis(40));
            if let Some(bands) = ear.bands(Instant::now()) {
                loud += 1;
                most = bands.iter().copied().fold(most, f32::max);
                if loud == 20 {
                    println!("{:.1?}", bands);
                }
            }
        }
        println!("{loud} of 75 pictures with sound, highest {most:.2}");
        drop(ear);
        std::thread::sleep(Duration::from_millis(300));
    }
}
