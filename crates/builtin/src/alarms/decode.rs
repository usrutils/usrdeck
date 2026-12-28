// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Sound files become samples.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

/// Of a file of the user. A whole album would need too much memory.
const SECONDS: usize = 180;

#[derive(Debug)]
pub struct Samples {
    /// Left and right take turns.
    pub list: Vec<i16>,
    pub rate: u32,
    /// 1 or 2.
    pub channels: u8,
}

pub fn file(path: &Path) -> Result<Samples, String> {
    let name = path.display();
    // Windows does not even open a folder.
    if path.is_dir() {
        return Err(format!("{name} is not a file"));
    }
    let file = File::open(path).map_err(|error| format!("Cannot open {name}: {error}"))?;
    // A pipe or a device could hang or never end.
    if !file.metadata().is_ok_and(|about| about.is_file()) {
        return Err(format!("{name} is not a file"));
    }
    let read = read(Box::new(file));
    read.map_err(|error| format!("Cannot play {name}: {error}"))
}

pub fn bytes(file: &'static [u8]) -> Result<Samples, String> {
    read(Box::new(Cursor::new(file))).map_err(|error| format!("Cannot play this sound: {error}"))
}

fn read(source: Box<dyn MediaSource>) -> Result<Samples, String> {
    let words = |error: Error| error.to_string();
    let stream = MediaSourceStream::new(source, Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "it is no OGG Vorbis, MP3, FLAC or WAV file")?;
    let track = format.default_track(TrackType::Audio);
    let track = track.ok_or("there is no sound in it")?;
    let (number, params) = (track.id, track.codec_params.as_ref());
    let params = params.and_then(|params| params.audio());
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(
            params.ok_or("there is no sound in it")?,
            &AudioDecoderOptions::default(),
        )
        .map_err(words)?;
    let mut samples = Samples {
        list: Vec::new(),
        rate: 0,
        channels: 0,
    };
    let mut part: Vec<i16> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Many files are cut off. What is there can be played.
            Err(_) if !samples.list.is_empty() => break,
            Err(error) => return Err(words(error)),
        };
        if packet.track_id != number {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(words(error)),
        };
        let (rate, channels) = (decoded.spec().rate(), decoded.num_planes());
        if !(4000..=384_000).contains(&rate) || channels == 0 {
            return Err("its sound is of an odd kind".into());
        }
        let kept = channels.min(2);
        if samples.rate == 0 {
            (samples.rate, samples.channels) = (rate, kept as u8);
        } else if (samples.rate, usize::from(samples.channels)) != (rate, kept) {
            // It changes in the middle, which nobody does on purpose.
            break;
        }
        decoded.copy_to_vec_interleaved(&mut part);
        let frames = part.chunks_exact(channels);
        samples.list.extend(frames.flat_map(|frame| &frame[..kept]));
        if samples.list.len() >= SECONDS * rate as usize * kept {
            break;
        }
    }
    if samples.list.is_empty() {
        return Err("there is no sound in it".into());
    }
    Ok(samples)
}
