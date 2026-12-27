// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::sync::Arc;
use std::thread;

use super::*;

/// What the made-up server got.
#[derive(Default)]
struct Heard {
    params: Option<PlaybackStreamParams>,
    sound: Vec<i16>,
    drained: bool,
}

const FIRST: u32 = 4000;
const MORE: u32 = 2000;

/// Asks for more every few milliseconds, like a device that plays very fast.
fn serve(mut socket: UnixStream, answers: bool) -> Heard {
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    let mut heard = Heard::default();
    loop {
        let Ok(head) = protocol::read_descriptor(&mut reader) else {
            return heard;
        };
        let mut body = vec![0; head.length as usize];
        reader.read_exact(&mut body).unwrap();
        if head.channel != u32::MAX {
            let samples = body.as_chunks().0.iter();
            heard
                .sound
                .extend(samples.map(|two| i16::from_le_bytes(*two)));
            thread::sleep(Duration::from_millis(2));
            let request = protocol::Request {
                channel: 5,
                length: MORE,
            };
            let request = Command::Request(request);
            // It may have hung up.
            let _ = protocol::write_command_message(&mut socket, u32::MAX, &request, VERSION);
            continue;
        }
        let (number, command) =
            Command::read_tag_prefixed(&mut Cursor::new(&body[..]), VERSION).unwrap();
        match command {
            Command::Auth(_) => {
                let reply = protocol::AuthReply {
                    version: VERSION,
                    use_memfd: false,
                    use_shm: false,
                };
                protocol::write_reply_message(&mut socket, number, &reply, VERSION).unwrap();
            }
            Command::SetClientName(_) => {
                let reply = protocol::SetClientNameReply { client_id: 1 };
                protocol::write_reply_message(&mut socket, number, &reply, VERSION).unwrap();
            }
            Command::CreatePlaybackStream(params) if answers => {
                let reply = CreatePlaybackStreamReply {
                    channel: 5,
                    requested_bytes: FIRST,
                    sample_spec: params.sample_spec,
                    channel_map: params.channel_map,
                    ..CreatePlaybackStreamReply::default()
                };
                heard.params = Some(params);
                protocol::write_reply_message(&mut socket, number, &reply, VERSION).unwrap();
            }
            Command::CreatePlaybackStream(_) => {
                protocol::write_error(&mut socket, number, &protocol::PulseError::NoEntity)
                    .unwrap();
            }
            Command::DrainPlaybackStream(5) => {
                heard.drained = true;
                protocol::write_ack_message(&mut socket, number).unwrap();
            }
            other => panic!("{other:?}"),
        }
    }
}

fn samples(count: usize, channels: u8) -> Samples {
    Samples {
        list: vec![10_000; count * usize::from(channels)],
        rate: 48_000,
        channels,
    }
}

fn plan(loops: bool) -> Plan {
    Plan {
        gain: 0.5,
        loops,
        longest: Duration::from_secs(600),
    }
}

#[test]
fn a_sound_is_played_once_and_to_its_end() {
    let (own, server) = UnixStream::pair().unwrap();
    let server = thread::spawn(move || serve(server, true));
    play_on(own, &samples(9001, 2), &plan(false), &Flags::default()).unwrap();
    let heard = server.join().unwrap();
    assert!(heard.drained);
    assert_eq!(heard.sound.len(), 9001 * 2);
    assert_eq!(heard.sound[0], 0, "it starts softly");
    assert!(heard.sound[1000..].iter().all(|sample| *sample == 5000));
    let params = heard.params.unwrap();
    let role = params.props.get(Prop::MediaRole).unwrap();
    assert_eq!(role, b"alarm\0");
    assert_eq!(params.sample_spec.channels, 2);
}

#[test]
fn a_loop_goes_on_until_it_is_stopped_and_fades_out() {
    let (own, server) = UnixStream::pair().unwrap();
    let server = thread::spawn(move || serve(server, true));
    let flags = Arc::new(Flags::default());
    let shared = flags.clone();
    let player = thread::spawn(move || play_on(own, &samples(700, 1), &plan(true), &shared));
    thread::sleep(Duration::from_millis(100));
    assert!(!player.is_finished());
    flags.stopped.store(true, Ordering::Relaxed);
    let stopped = Instant::now();
    player.join().unwrap().unwrap();
    assert!(stopped.elapsed() < STOPS);
    let heard = server.join().unwrap();
    assert!(heard.sound.len() > 700 * 3 && heard.drained);
    let last = &heard.sound[heard.sound.len() - 960..];
    assert!(last[0] == 5000 && last[959] < 50);
    assert!(last.is_sorted_by(|one, next| one >= next));
}

#[test]
fn a_refusal_is_an_error() {
    let (own, server) = UnixStream::pair().unwrap();
    let server = thread::spawn(move || serve(server, false));
    let played = play_on(own, &samples(10, 1), &plan(true), &Flags::default());
    assert!(matches!(played, Err(ProtocolError::ServerError(_))));
    server.join().unwrap();
}

#[test]
fn nobody_has_to_hear_a_loop_forever() {
    let samples = samples(1000, 1);
    let plan = plan(true);
    let mut reader = Reader::new(&samples, &plan);
    let mut frames = 0;
    while !reader.is_over() {
        frames += reader.next(480_000).len() as u64 / 2;
    }
    assert_eq!(frames, 600 * 48_000);
}
