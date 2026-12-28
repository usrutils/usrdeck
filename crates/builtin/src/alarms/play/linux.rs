// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The sound server asks for more when it has played some. PipeWire and PulseAudio understand the
//! same messages.

use std::ffi::CString;
use std::io::{BufRead, BufReader, Cursor, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pulseaudio::protocol::{
    self, ChannelMap, Command, CreatePlaybackStreamReply, PlaybackStreamParams, Prop, Props,
    ProtocolError, PulseError, SampleFormat, SampleSpec, TagStructRead, TagStructReader,
};

use super::{FAREWELL, How, Sound};
use crate::audio::{LONGEST, VERSION, greet};

/// A server that takes longer for an answer hangs.
const PATIENCE: Duration = Duration::from_secs(5);
/// How often it looks whether somebody has stopped it, when the server says nothing.
const LOOK: Duration = Duration::from_millis(50);
/// The server has this much of the sound at a time. Less stops sooner, more survives a busy
/// computer.
const AHEAD: Duration = Duration::from_millis(100);
const AWAY: &str = "There is no sound server, so no sound can be played";
const CREATE: u32 = 10;
const DRAIN: u32 = 11;

/// Until the sound is over or stopped.
pub fn play(sound: &mut dyn Sound, how: &How, stopped: &AtomicBool) -> Result<(), String> {
    let path = pulseaudio::socket_path_from_env().ok_or(AWAY)?;
    let socket = UnixStream::connect(path).map_err(|_| AWAY)?;
    play_on(socket, sound, how, stopped).map_err(|error| match error {
        ProtocolError::ServerError(PulseError::NoEntity) if how.device.is_some() => {
            "The output of this sound is not there".into()
        }
        error => format!("The sound server cannot play this: {error}"),
    })
}

fn request(sound: &dyn Sound, how: &How) -> Command {
    let mut props = Props::new();
    props.set(Prop::MediaName, how.name);
    // Mixers can treat it in another way than music.
    props.set(
        Prop::MediaRole,
        if how.is_alarm { c"alarm" } else { c"game" },
    );
    let bytes = sound.rate() * u32::from(sound.channels()) * 2;
    let mut params = PlaybackStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::S16Le,
            channels: sound.channels(),
            sample_rate: sound.rate(),
        },
        channel_map: match sound.channels() {
            1 => ChannelMap::mono(),
            _ => ChannelMap::stereo(),
        },
        sink_name: how.device_name().and_then(|name| CString::new(name).ok()),
        props,
        ..PlaybackStreamParams::default()
    };
    params.buffer_attr.max_length = u32::MAX;
    params.buffer_attr.target_length = (bytes as f32 * AHEAD.as_secs_f32()) as u32 & !3;
    // The server chooses the rest.
    params.buffer_attr.pre_buffering = u32::MAX;
    params.buffer_attr.minimum_request_length = u32::MAX;
    params.flags.adjust_latency = true;
    Command::CreatePlaybackStream(params)
}

fn play_on(
    mut socket: UnixStream,
    sound: &mut dyn Sound,
    how: &How,
    stopped: &AtomicBool,
) -> Result<(), ProtocolError> {
    socket.set_read_timeout(Some(PATIENCE))?;
    socket.set_write_timeout(Some(PATIENCE))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    greet(&mut socket, &mut reader)?;
    protocol::write_command_message(&mut socket, CREATE, &request(sound, how), VERSION)?;

    let start = Instant::now();
    let frame = u64::from(sound.channels()) * 2;
    let mut channel = None;
    // Bytes that the server wants and that it got no sound for yet.
    let mut wanted = 0;
    // All of the sound is there, and the server says when it has been heard.
    let mut is_drained = false;
    // Whatever happens, this is the latest.
    let mut end: Option<Instant> = None;
    let mut body = Vec::new();
    loop {
        if stopped.load(Ordering::Relaxed) {
            if channel.is_none() {
                return Ok(());
            }
            sound.stop();
            // The end goes out with the next request, which a device that sleeps never sends.
            end = end.or(Some(Instant::now() + how.stops));
        }
        // A device that sleeps asks for nothing.
        let is_late = channel.is_none() && start.elapsed() > PATIENCE
            || start.elapsed() > how.longest.saturating_add(FAREWELL)
            || end.is_some_and(|end| Instant::now() > end);
        if is_late {
            return Ok(());
        }
        if let Some(channel) = channel.filter(|_| !is_drained) {
            let bytes = sound.next(wanted / frame);
            if !bytes.is_empty() {
                wanted -= bytes.len() as u64;
                protocol::write_memblock(&mut socket, channel, &bytes, 0)?;
                socket.flush()?;
            }
            if sound.is_over() {
                let drain = Command::DrainPlaybackStream(channel);
                protocol::write_command_message(&mut socket, DRAIN, &drain, VERSION)?;
                is_drained = true;
                end = end.or(Some(Instant::now() + FAREWELL));
            }
        }

        // Only the wait for a new message is short, so that none is read by half.
        socket.set_read_timeout(Some(LOOK))?;
        match reader.fill_buf() {
            Ok([]) => return Err(ProtocolError::Io(ErrorKind::UnexpectedEof.into())),
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                continue;
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
        socket.set_read_timeout(Some(PATIENCE))?;
        let head = protocol::read_descriptor(&mut reader)?;
        if head.length > LONGEST {
            return Err(ProtocolError::Invalid("too long".into()));
        }
        body.resize(head.length as usize, 0);
        reader.read_exact(&mut body)?;
        if head.channel != u32::MAX {
            continue;
        }
        let mut body = Cursor::new(&body[..]);
        let (number, command) = Command::read_tag_prefixed(&mut body, VERSION)?;
        match command {
            Command::Reply if number == CREATE => {
                let mut rest = TagStructReader::new(&mut body, VERSION);
                let reply = CreatePlaybackStreamReply::read(&mut rest, VERSION)?;
                channel = Some(reply.channel);
                wanted = reply.requested_bytes.into();
            }
            Command::Reply if number == DRAIN => return Ok(()),
            Command::Request(request) if Some(request.channel) == channel => {
                wanted += u64::from(request.length);
            }
            Command::Error(error) => return Err(ProtocolError::ServerError(error)),
            // Somebody has closed it in a mixer.
            Command::PlaybackStreamKilled(_) => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
