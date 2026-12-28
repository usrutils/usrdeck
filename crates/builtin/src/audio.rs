// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Volumes of the computer and its apps, over the PulseAudio socket that PipeWire also offers.
//! The server tells about changes, so nothing is asked in between.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::io::{BufReader, Cursor, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pulseaudio::protocol::{
    self, AuthParams, ChannelVolume, Command, Prop, Props, ProtocolError, ServerInfo,
    SetDeviceMuteParams, SetDeviceVolumeParams, SetStreamMuteParams, SetStreamVolumeParams,
    SinkInfo, SinkInputInfo, SourceInfo, SubscriptionEventFacility, SubscriptionMask,
    TagStructRead, TagStructReader, Volume,
};

use crate::worker::{Number, spawn};

pub const VERSION: u16 = protocol::MAX_VERSION;
pub const AGAIN: Duration = Duration::from_secs(5);
/// Longer messages are not real.
pub const LONGEST: u32 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Output,
    Input,
    App,
}

/// The number of a device or stream and the volumes of its channels.
pub type Part = (u32, ChannelVolume);

#[derive(Clone, Debug, PartialEq)]
pub struct Volumed {
    pub kind: Kind,
    pub name: String,
    /// An app may play several streams. They change together.
    pub parts: Vec<Part>,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// The default devices.
    pub output: Option<Volumed>,
    pub input: Option<Volumed>,
    /// By name, those that play first.
    pub apps: Vec<Volumed>,
    pub outputs: Vec<Device>,
    /// Without the copies of outputs.
    pub inputs: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// Stays the same after a restart.
    pub id: String,
    pub is_default: bool,
    pub what: Volumed,
}

impl Volumed {
    /// Of the loudest channel, 1 is 100 %.
    pub fn volume(&self) -> f32 {
        let volumes = self.parts.iter().flat_map(|(_, volume)| volume.channels());
        let loudest = volumes.map(Volume::as_u32).max().unwrap_or(0);
        loudest as f32 / Volume::NORM.as_u32() as f32
    }
}

/// The same balance between the channels at another volume.
fn scaled(old: &ChannelVolume, to: f32) -> ChannelVolume {
    let norm = Volume::NORM.as_u32() as f32;
    let loudest = old.channels().iter().map(Volume::as_u32).max().unwrap_or(0) as f32;
    let mut new = ChannelVolume::empty();
    for channel in old.channels() {
        let part = if loudest > 0.0 {
            channel.as_u32() as f32 / loudest
        } else {
            1.0
        };
        let raw = (part * to.max(0.0) * norm).round() as u32;
        new.push(Volume::from_u32_clamped(raw));
    }
    new
}

#[derive(Default)]
struct Shared {
    socket: Option<UnixStream>,
    stopped: bool,
}

/// The connection. It ends when this is dropped.
pub struct Link {
    /// Every report comes with it.
    pub number: Number,
    shared: Arc<Mutex<Shared>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared);
        shared.stopped = true;
        if let Some(socket) = shared.socket.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

impl Link {
    /// Without a server.
    #[cfg(test)]
    pub fn fake() -> Self {
        Self {
            number: Number::next(),
            shared: Arc::default(),
        }
    }

    fn send(&self, commands: impl Iterator<Item = Command>) -> Result<(), String> {
        let mut shared = lock(&self.shared);
        let missing = || "The sound server is not running".to_string();
        let socket = shared.socket.as_mut().ok_or_else(missing)?;
        for command in commands {
            protocol::write_command_message(socket, CHANGE, &command, VERSION)
                .map_err(|error| format!("The sound server did not take it: {error}"))?;
        }
        Ok(())
    }

    pub fn set_volume(&self, target: &Volumed, to: f32) -> Result<(), String> {
        let kind = target.kind;
        self.send(target.parts.iter().map(|(index, old)| {
            let (index, volume) = (*index, scaled(old, to));
            let device = SetDeviceVolumeParams {
                device_index: Some(index),
                device_name: None,
                volume,
            };
            match kind {
                Kind::Output => Command::SetSinkVolume(device),
                Kind::Input => Command::SetSourceVolume(device),
                Kind::App => Command::SetSinkInputVolume(SetStreamVolumeParams { index, volume }),
            }
        }))
    }

    pub fn set_mute(&self, target: &Volumed, mute: bool) -> Result<(), String> {
        let kind = target.kind;
        self.send(target.parts.iter().map(|(index, _)| {
            let index = *index;
            let device = SetDeviceMuteParams {
                device_index: Some(index),
                device_name: None,
                mute,
            };
            match kind {
                Kind::Output => Command::SetSinkMute(device),
                Kind::Input => Command::SetSourceMute(device),
                Kind::App => Command::SetSinkInputMute(SetStreamMuteParams { index, mute }),
            }
        }))
    }
}

pub fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `report` gets None while there is no server, and returns false when nobody listens.
pub fn connect(report: impl Fn(Number, Option<Sound>) -> bool + Send + 'static) -> Link {
    let open = || UnixStream::connect(pulseaudio::socket_path_from_env()?).ok();
    connect_with(open, report)
}

fn connect_with(
    open: impl Fn() -> Option<UnixStream> + Send + 'static,
    report: impl Fn(Number, Option<Sound>) -> bool + Send + 'static,
) -> Link {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let number = Number::next();
    let report = move |sound| report(number, sound);
    let link = Link {
        number,
        shared: shared.clone(),
    };
    spawn("sound", move || {
        loop {
            if let Some(socket) = open() {
                // The end of the connection is no news, the next one comes soon.
                let _ = listen(socket, &shared, &report);
            }
            if lock(&shared).stopped || !report(None) {
                return;
            }
            lock(&shared).socket = None;
            std::thread::sleep(AGAIN);
            if lock(&shared).stopped {
                return;
            }
        }
    });
    link
}

/// The numbers of the requests, to know the answers.
const SERVER: u32 = 10;
const SINKS: u32 = 11;
const SOURCES: u32 = 12;
const STREAMS: u32 = 13;
const SUBSCRIBE: u32 = 14;
const CHANGE: u32 = 100;

/// What the server said last.
#[derive(Default)]
struct Server {
    info: ServerInfo,
    sinks: Vec<SinkInfo>,
    sources: Vec<SourceInfo>,
    streams: Vec<SinkInputInfo>,
}

/// Every connection starts with this.
pub fn greet(
    socket: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
) -> Result<(), ProtocolError> {
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
    let auth = Command::Auth(AuthParams {
        version: VERSION,
        supports_shm: false,
        supports_memfd: false,
        cookie: cookie.unwrap_or_default(),
    });
    protocol::write_command_message(socket, 0, &auth, VERSION)?;
    let (_, reply) = protocol::read_reply_message::<protocol::AuthReply>(reader, VERSION)?;
    if reply.version < VERSION {
        // Older than PulseAudio 15. The messages would be read wrongly.
        return Err(ProtocolError::UnsupportedVersion(reply.version));
    }
    let mut props = Props::new();
    props.set(Prop::ApplicationName, c"usrdeck");
    protocol::write_command_message(socket, 1, &Command::SetClientName(props), VERSION)?;
    protocol::read_reply_message::<protocol::SetClientNameReply>(reader, VERSION)?;
    Ok(())
}

fn listen(
    mut socket: UnixStream,
    shared: &Mutex<Shared>,
    report: &impl Fn(Option<Sound>) -> bool,
) -> Result<(), ProtocolError> {
    let mut reader = BufReader::new(socket.try_clone()?);
    greet(&mut socket, &mut reader)?;

    let mask = SubscriptionMask::SINK
        | SubscriptionMask::SOURCE
        | SubscriptionMask::SINK_INPUT
        | SubscriptionMask::SERVER;
    let subscribe = Command::Subscribe(mask);
    protocol::write_command_message(&mut socket, SUBSCRIBE, &subscribe, VERSION)?;
    {
        let mut shared = lock(shared);
        if shared.stopped {
            return Ok(());
        }
        shared.socket = Some(socket.try_clone()?);
    }
    // Every write from here on needs the lock, because changes come from another thread.
    let ask = |what: u32| {
        let command = match what {
            SERVER => Command::GetServerInfo,
            SINKS => Command::GetSinkInfoList,
            SOURCES => Command::GetSourceInfoList,
            _ => Command::GetSinkInputInfoList,
        };
        match lock(shared).socket.as_mut() {
            Some(socket) => protocol::write_command_message(socket, what, &command, VERSION),
            None => Ok(()),
        }
    };

    let mut server = Server::default();
    let mut waiting: BTreeMap<u32, bool> = BTreeMap::new();
    for what in [SERVER, SINKS, SOURCES, STREAMS] {
        ask(what)?;
        waiting.insert(what, false);
    }
    let mut last = None;
    loop {
        let head = protocol::read_descriptor(&mut reader)?;
        if head.length > LONGEST {
            return Err(ProtocolError::Invalid("too long".into()));
        }
        let mut body = vec![0; head.length as usize];
        reader.read_exact(&mut body)?;
        let mut body = Cursor::new(body);
        let (number, command) = Command::read_tag_prefixed(&mut body, VERSION)?;
        match command {
            Command::Reply => {
                let mut rest = TagStructReader::new(&mut body, VERSION);
                match number {
                    SERVER => server.info = ServerInfo::read(&mut rest, VERSION)?,
                    SINKS => server.sinks = Vec::read(&mut rest, VERSION)?,
                    SOURCES => server.sources = Vec::read(&mut rest, VERSION)?,
                    STREAMS => server.streams = Vec::read(&mut rest, VERSION)?,
                    _ => continue,
                }
                // Changed again while the answer was on its way.
                if waiting.remove(&number) == Some(true) {
                    ask(number)?;
                    waiting.insert(number, false);
                }
                let first = [SERVER, SINKS, SOURCES, STREAMS];
                if last.is_none() && first.iter().any(|what| waiting.contains_key(what)) {
                    continue;
                }
                let sound = server.sound();
                if last.as_ref() != Some(&sound) {
                    if !report(Some(sound.clone())) {
                        return Ok(());
                    }
                    last = Some(sound);
                }
            }
            Command::SubscribeEvent(event) => {
                let what = match event.event_facility {
                    SubscriptionEventFacility::Server => SERVER,
                    SubscriptionEventFacility::Sink => SINKS,
                    SubscriptionEventFacility::Source => SOURCES,
                    SubscriptionEventFacility::SinkInput => STREAMS,
                    _ => continue,
                };
                if let Some(again) = waiting.get_mut(&what) {
                    *again = true;
                } else {
                    ask(what)?;
                    waiting.insert(what, false);
                }
            }
            // A stream that ended while its volume changed. Nothing is wrong then.
            _ => {}
        }
    }
}

fn words(text: &CStr) -> String {
    text.to_string_lossy().trim().to_string()
}

impl Server {
    fn sound(&self) -> Sound {
        let sinks = self.sinks.iter().map(|sink| Device {
            id: format!("output:{}", sink.name.to_string_lossy()),
            is_default: self.info.default_sink_name.as_ref() == Some(&sink.name),
            what: Volumed {
                kind: Kind::Output,
                name: words(sink.description.as_ref().unwrap_or(&sink.name)),
                parts: vec![(sink.index, sink.cvolume)],
                muted: sink.muted,
            },
        });
        let sources = self.sources.iter().map(|source| Device {
            id: format!("input:{}", source.name.to_string_lossy()),
            is_default: self.info.default_source_name.as_ref() == Some(&source.name),
            what: Volumed {
                kind: Kind::Input,
                name: words(source.description.as_ref().unwrap_or(&source.name)),
                parts: vec![(source.index, source.cvolume)],
                muted: source.muted,
            },
        });
        let (outputs, inputs): (Vec<Device>, Vec<Device>) = (sinks.collect(), sources.collect());
        let default = |devices: &[Device]| {
            let found = devices.iter().find(|device| device.is_default);
            found.map(|device| device.what.clone())
        };
        let (output, input) = (default(&outputs), default(&inputs));
        // An output has a copy of its sound that is listed as an input.
        let copies = self.sources.iter().map(|source| {
            source.monitor_of_sink_index.is_some() || source.name.to_bytes().ends_with(b".monitor")
        });
        let inputs = inputs.into_iter().zip(copies);
        let inputs = inputs
            .filter(|(_, is_copy)| !is_copy)
            .map(|(input, _)| input);
        let inputs = inputs.collect();
        // Those that play come first, for the setting "the app that plays".
        let mut streams: Vec<&SinkInputInfo> = self.streams.iter().collect();
        streams.sort_by_key(|stream| stream.corked);
        let mut apps: Vec<Volumed> = Vec::new();
        for stream in streams {
            let Some(name) = app_name(&stream.props).filter(|_| stream.has_volume) else {
                continue;
            };
            let part = (stream.index, stream.cvolume);
            if let Some(app) = apps.iter_mut().find(|app| app.name == name) {
                app.parts.push(part);
                app.muted &= stream.muted;
            } else {
                apps.push(Volumed {
                    kind: Kind::App,
                    name,
                    parts: vec![part],
                    muted: stream.muted,
                });
            }
        }
        Sound {
            output,
            input,
            apps,
            outputs,
            inputs,
        }
    }
}

pub fn property(props: &Props, name: &CStr) -> Option<String> {
    let value = props.get_bytes(name)?;
    let text = String::from_utf8_lossy(value);
    let text = text.trim_matches(['\0', ' ']).to_string();
    Some(text).filter(|text| !text.is_empty())
}

/// None for the connections between virtual devices, which are streams, too.
pub fn app_name(props: &Props) -> Option<String> {
    if property(props, c"node.link-group").is_some() {
        return None;
    }
    let name = property(props, c"application.name");
    name.or_else(|| property(props, c"application.process.binary"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::sync::mpsc::channel;

    fn volume(channels: &[f32]) -> ChannelVolume {
        let mut volume = ChannelVolume::empty();
        for channel in channels {
            volume.push(Volume::from_u32_clamped((channel * 65536.0) as u32));
        }
        volume
    }

    #[test]
    fn the_balance_stays() {
        assert_eq!(scaled(&volume(&[0.5, 0.25]), 1.0), volume(&[1.0, 0.5]));
        assert_eq!(scaled(&volume(&[0.0, 0.0]), 0.5), volume(&[0.5, 0.5]));
        assert_eq!(scaled(&volume(&[0.5, 0.25]), 0.0), volume(&[0.0, 0.0]));
    }

    fn stream(index: u32, name: &CStr, group: bool, corked: bool) -> SinkInputInfo {
        let mut props = Props::new();
        props.set(Prop::ApplicationName, name);
        if group {
            props.set_bytes(c"node.link-group", b"loopback\0");
        }
        SinkInputInfo {
            index,
            props,
            corked,
            has_volume: true,
            cvolume: volume(&[0.5, 0.5]),
            ..SinkInputInfo::default()
        }
    }

    #[test]
    fn streams_become_apps() {
        let server = Server {
            streams: vec![
                stream(1, c"Paused", false, true),
                stream(2, c"Mixer", true, false),
                stream(3, c"Browser", false, false),
                stream(4, c"Browser", false, false),
            ],
            ..Server::default()
        };
        let apps = server.sound().apps;
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Browser", "Paused"]);
        assert_eq!(apps[0].parts.len(), 2);
        assert_eq!(apps[0].volume(), 0.5);
    }

    /// A server that knows one sink.
    fn serve(mut socket: UnixStream, changes: std::sync::mpsc::Sender<Command>) {
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let sink = SinkInfo {
            index: 7,
            name: c"speakers".into(),
            description: Some(c"Speakers".into()),
            cvolume: volume(&[0.4, 0.4]),
            ..SinkInfo::new_dummy(7)
        };
        while let Ok((number, command)) = protocol::read_command_message(&mut reader, VERSION) {
            let socket = &mut socket;
            match command {
                Command::Auth(_) => {
                    let reply = protocol::AuthReply {
                        version: VERSION,
                        use_memfd: false,
                        use_shm: false,
                    };
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::SetClientName(_) => {
                    let reply = protocol::SetClientNameReply { client_id: 1 };
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::GetServerInfo => {
                    let reply = ServerInfo {
                        default_sink_name: Some(CString::from(c"speakers")),
                        ..ServerInfo::default()
                    };
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::GetSinkInfoList => {
                    let reply = vec![sink.clone()];
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::GetSourceInfoList => {
                    let reply = Vec::<SourceInfo>::new();
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::GetSinkInputInfoList => {
                    let reply = Vec::<SinkInputInfo>::new();
                    protocol::write_reply_message(socket, number, &reply, VERSION)
                }
                Command::Subscribe(_) => protocol::write_ack_message(socket, number),
                other => {
                    changes.send(other).unwrap();
                    protocol::write_ack_message(socket, number)
                }
            }
            .unwrap();
        }
    }

    #[test]
    fn volumes_go_to_the_server_and_back() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (changes, changed) = channel();
        std::thread::spawn(move || serve(theirs, changes));
        let (reports, reported) = channel();
        let ours = Mutex::new(Some(ours));
        let link = connect_with(
            move || ours.lock().unwrap().take(),
            move |_, sound| reports.send(sound).is_ok(),
        );
        let wait = Duration::from_secs(5);
        let sound = reported.recv_timeout(wait).unwrap().unwrap();
        let output = sound.output.unwrap();
        assert_eq!(output.name, "Speakers");
        assert!((output.volume() - 0.4).abs() < 0.001);
        link.set_volume(&output, 0.5).unwrap();
        let Command::SetSinkVolume(change) = changed.recv_timeout(wait).unwrap() else {
            panic!("something else changed");
        };
        assert_eq!(change.device_index, Some(7));
        assert_eq!(change.volume, volume(&[0.5, 0.5]));
        link.set_mute(&output, true).unwrap();
        assert!(matches!(
            changed.recv_timeout(wait).unwrap(),
            Command::SetSinkMute(SetDeviceMuteParams { mute: true, .. })
        ));
    }

    /// Only reads.
    #[test]
    #[ignore = "needs a sound server"]
    fn the_sound_of_this_computer() {
        let (reports, reported) = channel();
        let _link = connect(move |_, sound| reports.send(sound).is_ok());
        let sound = reported.recv_timeout(Duration::from_secs(5)).unwrap();
        let sound = sound.expect("no sound server");
        for one in sound.output.iter().chain(&sound.input).chain(&sound.apps) {
            println!(
                "{:?} {} {:.2} {}",
                one.kind,
                one.name,
                one.volume(),
                one.muted
            );
        }
        assert!(sound.output.is_some());
    }
}
