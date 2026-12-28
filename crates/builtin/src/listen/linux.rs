// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A recording stream of the sound server.

use std::collections::BTreeMap;
use std::io::{BufReader, Cursor, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;

use pulseaudio::protocol::{
    self, ChannelMap, Command, CreateRecordStreamReply, Prop, Props, ProtocolError,
    RecordStreamParams, SampleFormat, SampleSpec, ServerInfo, SinkInfo, SinkInputInfo,
    SubscriptionEventFacility, SubscriptionMask, TagStructRead, TagStructReader,
};

use super::{Source, State, hear};
use crate::audio::{AGAIN, LONGEST, VERSION, app_name, greet, lock, property};
use crate::spectrum::Spectrum;

/// Ends the connection.
pub struct Stop(UnixStream);

impl Stop {
    pub fn end(self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// Until nobody listens any more.
pub fn run(source: &Source, state: &Mutex<State>) {
    loop {
        let path = pulseaudio::socket_path_from_env();
        if let Some(socket) = path.and_then(|path| UnixStream::connect(path).ok()) {
            // The end of the connection is no news, the next one comes soon.
            let _ = listen(socket, source, state);
        }
        if lock(state).stopped {
            return;
        }
        lock(state).stop = None;
        std::thread::sleep(AGAIN);
        if lock(state).stopped {
            return;
        }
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
    // Of a long name such as `io.github.somebody.high-tide`, the sound may have only the end.
    let end = app.rsplit_once('.').map(|(_, end)| end);
    let names = [
        c"application.name",
        c"application.process.binary",
        c"application.id",
    ];
    let mut names = names.into_iter().filter_map(|name| property(props, name));
    names.any(|name| {
        let name = name.to_lowercase();
        let is_end = || end.is_some_and(|end| name.replace(' ', "-") == end);
        name == app
            || is_end()
            || name.split(' ').next() == Some(&app)
            || name.ends_with(&format!(".{app}"))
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
        state.stop = Some(Stop(socket.try_clone()?));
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
                let samples = body.as_chunks().0.iter();
                hear(state, samples.map(|four| f32::from_le_bytes(*four)));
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
}
