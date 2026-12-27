// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Gives samples to the sound server, which asks for more when it has played some. PipeWire and
//! PulseAudio understand the same messages.

use std::io::{BufRead, BufReader, Cursor, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pulseaudio::protocol::{
    self, ChannelMap, Command, CreatePlaybackStreamReply, PlaybackStreamParams, Prop, Props,
    ProtocolError, SampleFormat, SampleSpec, TagStructRead, TagStructReader,
};

use super::decode::Samples;
use super::{Flags, Plan};
use crate::audio::{LONGEST, VERSION, greet};

/// A server that takes longer for an answer hangs.
const PATIENCE: Duration = Duration::from_secs(5);
/// How often it looks whether somebody has stopped it, when the server says nothing.
const LOOK: Duration = Duration::from_millis(50);
/// The server has this much of the sound at a time. Less stops sooner, more survives a busy
/// computer.
const AHEAD: Duration = Duration::from_millis(100);
/// Without these, starting and stopping would click.
const RISE: Duration = Duration::from_millis(3);
const FALL: Duration = Duration::from_millis(20);
/// After the last sample, the server may need this long to play what it has.
const FAREWELL: Duration = Duration::from_secs(2);
/// The same for a sound that somebody has stopped.
const STOPS: Duration = Duration::from_millis(400);

const AWAY: &str = "There is no sound server, so no sound can be played";
const CREATE: u32 = 10;
const DRAIN: u32 = 11;

/// Where it is in the sound.
struct Reader<'a> {
    samples: &'a Samples,
    plan: &'a Plan,
    /// Frames that were read.
    passed: u64,
    /// The first frame that is not played any more, once it is known.
    end: u64,
    /// The first frame that gets quieter.
    falls: u64,
}

impl<'a> Reader<'a> {
    fn new(samples: &'a Samples, plan: &'a Plan) -> Self {
        let mut new = Self {
            samples,
            plan,
            passed: 0,
            end: u64::MAX,
            falls: u64::MAX,
        };
        let longest = new.frames(plan.longest);
        new.end = match plan.loops {
            true => longest,
            false => longest.min(new.length()),
        };
        if new.end == longest {
            new.falls = longest.saturating_sub(new.frames(FALL));
        }
        new
    }

    fn length(&self) -> u64 {
        (self.samples.list.len() / usize::from(self.samples.channels)) as u64
    }

    fn frames(&self, time: Duration) -> u64 {
        (time.as_secs_f64() * f64::from(self.samples.rate)) as u64
    }

    /// Fades out from here.
    fn stop(&mut self) {
        self.falls = self.falls.min(self.passed);
        self.end = self.end.min(self.falls + self.frames(FALL));
    }

    fn is_over(&self) -> bool {
        self.passed >= self.end
    }

    /// The next frames as bytes. Fewer than asked for at the end.
    fn next(&mut self, most: u64) -> Vec<u8> {
        let channels = usize::from(self.samples.channels);
        let count = most.min(self.end.saturating_sub(self.passed));
        let (rise, fall) = (self.frames(RISE).max(1), self.frames(FALL).max(1));
        let mut bytes = Vec::with_capacity(count as usize * channels * 2);
        for frame in self.passed..self.passed + count {
            let start = (frame as f32 / rise as f32).min(1.0);
            let past = frame.saturating_sub(self.falls) as f32 / fall as f32;
            let gain = self.plan.gain * start * (1.0 - past).max(0.0);
            let place = (frame % self.length()) as usize * channels;
            for sample in &self.samples.list[place..place + channels] {
                let sample = (f32::from(*sample) * gain).round() as i16;
                bytes.extend(sample.to_le_bytes());
            }
        }
        self.passed += count;
        bytes
    }
}

/// Until the sound is over or stopped.
pub fn play(samples: &Samples, plan: &Plan, flags: &Flags) -> Result<(), String> {
    let path = pulseaudio::socket_path_from_env().ok_or(AWAY)?;
    let socket = UnixStream::connect(path).map_err(|_| AWAY)?;
    play_on(socket, samples, plan, flags)
        .map_err(|error| format!("The sound server cannot play this: {error}"))
}

fn request(samples: &Samples) -> Command {
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Alarm");
    // Mixers can treat it in another way than music.
    props.set(Prop::MediaRole, c"alarm");
    let bytes = samples.rate * u32::from(samples.channels) * 2;
    let mut params = PlaybackStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::S16Le,
            channels: samples.channels,
            sample_rate: samples.rate,
        },
        channel_map: match samples.channels {
            1 => ChannelMap::mono(),
            _ => ChannelMap::stereo(),
        },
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
    samples: &Samples,
    plan: &Plan,
    flags: &Flags,
) -> Result<(), ProtocolError> {
    socket.set_read_timeout(Some(PATIENCE))?;
    socket.set_write_timeout(Some(PATIENCE))?;
    let mut reader = BufReader::new(socket.try_clone()?);
    greet(&mut socket, &mut reader)?;
    protocol::write_command_message(&mut socket, CREATE, &request(samples), VERSION)?;

    let start = Instant::now();
    let mut sound = Reader::new(samples, plan);
    let frame = u64::from(samples.channels) * 2;
    let mut channel = None;
    // Bytes that the server wants and that it got no sound for yet.
    let mut wanted = 0;
    // All of the sound is there, and the server says when it has been heard.
    let mut is_drained = false;
    // Whatever happens, this is the latest.
    let mut end: Option<Instant> = None;
    let mut body = Vec::new();
    loop {
        if flags.stopped.load(Ordering::Relaxed) {
            if channel.is_none() {
                return Ok(());
            }
            sound.stop();
            // The end goes out with the next request, which a device that sleeps never sends.
            end = end.or(Some(Instant::now() + STOPS));
        }
        // A device that sleeps asks for nothing.
        let is_late = channel.is_none() && start.elapsed() > PATIENCE
            || start.elapsed() > plan.longest + FAREWELL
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
#[path = "play_tests.rs"]
mod tests;
