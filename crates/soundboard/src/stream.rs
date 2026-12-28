// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Reads a sound file bit by bit, so a file of many hours needs no more memory than a short one.

use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

pub struct Stream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    time_base: Option<TimeBase>,
    rate: u32,
    /// In the file.
    planes: usize,
    /// If the file says it.
    seconds: Option<f64>,
    /// Decoded already, to know what kind of sound it is.
    first: Vec<i16>,
    /// Frames to leave out after a jump.
    skip: u64,
}

/// Opens a file, if it is one with sound in it.
pub fn open(path: &Path) -> Result<Stream, String> {
    let name = path.display();
    if !path.exists() {
        return Err(format!("{name} is not there"));
    }
    // Windows does not even open a folder. A pipe or a device could hang or never end.
    if !path.is_file() {
        return Err(format!("{name} is not a file"));
    }
    let file = File::open(path).map_err(|error| format!("Cannot open {name}: {error}"))?;
    Stream::new(file).map_err(|error| format!("Cannot play {name}: {error}"))
}

pub(crate) fn probe(file: File) -> Result<Box<dyn FormatReader>, String> {
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let format = symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    );
    format.map_err(|_| "it is no OGG Vorbis, MP3, FLAC or WAV file".into())
}

/// How long the sound is, if the file says it.
pub(crate) fn seconds(format: &dyn FormatReader) -> Option<f64> {
    let track = format.default_track(TrackType::Audio)?;
    let time = track.time_base?.calc_duration(track.duration?)?;
    Some(time.as_secs_f64()).filter(|seconds| *seconds > 0.0)
}

impl Stream {
    fn new(file: File) -> Result<Self, String> {
        let format = probe(file)?;
        let track = format.default_track(TrackType::Audio);
        let track = track.ok_or("there is no sound in it")?;
        let params = track.codec_params.as_ref();
        let params = params.and_then(|params| params.audio());
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(
                params.ok_or("there is no sound in it")?,
                &AudioDecoderOptions::default(),
            )
            .map_err(|error| error.to_string())?;
        let mut stream = Self {
            track: track.id,
            time_base: track.time_base,
            seconds: seconds(format.as_ref()),
            format,
            decoder,
            rate: 0,
            planes: 0,
            first: Vec::new(),
            skip: 0,
        };
        let mut first = Vec::new();
        if !stream.read(&mut first)? {
            return Err("there is no sound in it".into());
        }
        stream.first = first;
        Ok(stream)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// 1 or 2. Of more channels, only the first two are read.
    pub fn channels(&self) -> u8 {
        self.planes.min(2) as u8
    }

    pub fn seconds(&self) -> Option<f64> {
        self.seconds
    }

    /// Adds the next samples, where left and right take turns. False: that was all.
    pub fn read(&mut self, into: &mut Vec<i16>) -> Result<bool, String> {
        if !self.first.is_empty() {
            into.append(&mut self.first);
            return Ok(true);
        }
        let mut part: Vec<i16> = Vec::new();
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(false),
                // Many files are cut off. What is there can be played.
                Err(_) if self.rate != 0 => return Ok(false),
                Err(error) => return Err(error.to_string()),
            };
            if packet.track_id != self.track {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(_)) => continue,
                Err(error) => return Err(error.to_string()),
            };
            let (rate, planes) = (decoded.spec().rate(), decoded.num_planes());
            if !(4000..=384_000).contains(&rate) || planes == 0 {
                return Err("its sound is of an odd kind".into());
            }
            if self.rate == 0 {
                (self.rate, self.planes) = (rate, planes);
            } else if (self.rate, self.planes) != (rate, planes) {
                // It changes in the middle, which nobody does on purpose.
                return Ok(false);
            }
            decoded.copy_to_vec_interleaved(&mut part);
            let kept = planes.min(2);
            let frames = part.len() / planes;
            let skipped = (frames as u64).min(self.skip) as usize;
            self.skip -= skipped as u64;
            if skipped == frames {
                continue;
            }
            let frames = part.chunks_exact(planes).skip(skipped);
            into.extend(frames.flat_map(|frame| &frame[..kept]));
            return Ok(true);
        }
    }

    /// Goes on from there.
    pub fn seek(&mut self, seconds: f64) -> Result<(), String> {
        let time = Time::try_from_secs_f64(seconds.max(0.0)).ok_or("there is no such place")?;
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track),
        };
        let found = self.format.seek(SeekMode::Accurate, to);
        let found = found.map_err(|_| "it is not possible to jump in this file")?;
        self.decoder.reset();
        self.first.clear();
        let place = |stamp| Some(self.time_base?.calc_time(stamp)?.as_secs_f64());
        let missing = place(found.required_ts).zip(place(found.actual_ts));
        let missing = missing.map_or(0.0, |(wanted, there)| (wanted - there).max(0.0));
        self.skip = (missing * f64::from(self.rate)).round() as u64;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A WAV file of 16 bits.
    pub fn wav(path: &Path, rate: u32, channels: u16, frames: u32, sample: impl Fn(u32) -> i16) {
        let size = frames * u32::from(channels) * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(channels.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend((channels * 2).to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(size.to_le_bytes());
        for frame in 0..frames {
            for _ in 0..channels {
                bytes.extend(sample(frame).to_le_bytes());
            }
        }
        std::fs::write(path, bytes).unwrap();
    }

    fn place(name: &str) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        (folder, path)
    }

    #[test]
    fn all_of_a_file_is_read_and_it_can_jump() {
        let (_folder, path) = place("count.wav");
        wav(&path, 8000, 2, 16_000, |frame| frame as i16);
        let mut stream = open(&path).unwrap();
        assert_eq!((stream.rate(), stream.channels()), (8000, 2));
        assert_eq!(stream.seconds(), Some(2.0));
        let mut all = Vec::new();
        while stream.read(&mut all).unwrap() {}
        assert_eq!(all.len(), 32_000);
        assert_eq!(&all[31_998..], [15_999, 15_999]);
        stream.seek(1.5).unwrap();
        let mut rest = Vec::new();
        while stream.read(&mut rest).unwrap() {}
        assert_eq!(rest[0], 12_000);
        assert_eq!(rest.len(), 8000);
    }

    #[test]
    fn a_problem_has_words() {
        let (folder, path) = place("a.mp3");
        let words = |path: &Path| open(path).err().unwrap();
        assert!(words(&path).ends_with("a.mp3 is not there"));
        assert!(words(folder.path()).ends_with("is not a file"));
        std::fs::write(&path, "not a sound").unwrap();
        assert!(words(&path).contains("it is no OGG"));
    }
}
