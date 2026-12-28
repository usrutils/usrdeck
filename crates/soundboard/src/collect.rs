// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Finds sound files and what they say about themselves.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use symphonia::core::formats::FormatReader;
use symphonia::core::meta::{StandardTag, StandardVisualKey, Tag, Visual};
use usrdeck_core::soundboard::Sound;
use usrdeck_pictures::Store;

use crate::{clean, is_sound, name_of, stream};

/// Folders inside of folders. More is a mistake or a link in a circle.
const DEEPEST: usize = 16;
/// The loudness that all get, as the average of the parts that are not quiet.
const EVEN: f64 = -18.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collected {
    pub sounds: Vec<Sound>,
    /// Files with the name of a sound that cannot be played, and why.
    pub left_out: Vec<(PathBuf, String)>,
}

/// All sounds in these files and folders. It reads the beginning of each file, so it belongs on a
/// thread of its own. `progress` gets how many are done and how many there are. After `stop`, it
/// returns what it has.
pub fn collect(
    paths: &[PathBuf],
    store: Option<&Store>,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Collected {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for path in paths {
        if path.is_dir() {
            walk(path, "", 0, &mut files, &mut seen, stop);
        } else if seen.insert(path.clone()) {
            files.push((path.clone(), String::new()));
        }
    }
    let mut collected = Collected::default();
    let all = files.len();
    for (done, (path, group)) in files.into_iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        progress(done, all);
        match read(&path, store) {
            Ok(sound) => collected.sounds.push(Sound { group, ..sound }),
            Err(problem) => collected.left_out.push((path, problem)),
        }
    }
    progress(all, all);
    collected
}

fn walk(
    folder: &Path,
    group: &str,
    depth: usize,
    files: &mut Vec<(PathBuf, String)>,
    seen: &mut HashSet<PathBuf>,
    stop: &AtomicBool,
) {
    if depth > DEEPEST || stop.load(Ordering::Relaxed) {
        return;
    }
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.sort();
    let is_hidden = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().starts_with('.')
    };
    for path in paths.into_iter().filter(|path| !is_hidden(path)) {
        if path.is_dir() {
            // A link could lead back to where we are.
            if !path.is_symlink() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let inner = match group {
                    "" => name.into_owned(),
                    group => format!("{group}/{name}"),
                };
                walk(&path, &inner, depth + 1, files, seen, stop);
            }
        } else if is_sound(&path) && seen.insert(path.clone()) {
            files.push((path, group.to_owned()));
        }
    }
}

fn read(path: &Path, store: Option<&Store>) -> Result<Sound, String> {
    // A pipe or a device could hang.
    if !path.is_file() {
        return Err("it is not a file".into());
    }
    let file = File::open(path).map_err(|error| error.to_string())?;
    let date = file.metadata().and_then(|about| about.modified()).ok();
    let date = date.and_then(|date| date.duration_since(UNIX_EPOCH).ok());
    let mut format = stream::probe(file)?;
    let (tag, cover) = about(format.as_mut());
    let picture = cover.zip(store).and_then(|(bytes, store)| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        store.add(&bytes, &name).ok()
    });
    Ok(Sound {
        source: path.to_string_lossy().into_owned(),
        name: name_of(path),
        tag,
        picture,
        date: date.map(|date| date.as_secs()),
        seconds: stream::seconds(format.as_ref()),
        ..Sound::default()
    })
}

/// The title and the cover.
fn about(format: &mut dyn FormatReader) -> (Option<String>, Option<Vec<u8>>) {
    let mut metadata = format.metadata();
    let Some(newest) = metadata.skip_to_latest() else {
        return (None, None);
    };
    let tracks = newest.per_track.iter().map(|track| &track.metadata);
    let all: Vec<_> = std::iter::once(&newest.media).chain(tracks).collect();
    let title = |tag: &Tag| match &tag.std {
        Some(StandardTag::TrackTitle(title)) => Some(title.trim().to_owned()),
        _ => None,
    };
    let titles = all.iter().flat_map(|part| &part.tags).filter_map(title);
    let title = titles.map(|title| clean(&title)).find(|it| !it.is_empty());
    let visuals: Vec<&Visual> = all.iter().flat_map(|part| &part.visuals).collect();
    let is_front = |visual: &&&Visual| visual.usage == Some(StandardVisualKey::FrontCover);
    let cover = visuals.iter().find(is_front).or(visuals.first());
    (title, cover.map(|visual| visual.data.to_vec()))
}

/// How much louder a file has to be for the usual loudness, in dB. It reads the whole file. None:
/// there is nothing to hear.
pub fn boost(path: &Path, stop: &AtomicBool) -> Result<Option<f64>, String> {
    let mut stream = stream::open(path)?;
    // Parts of 0.4 seconds, as in broadcasting. Speech with breaks must not count as quiet.
    let part = (stream.rate() as usize * usize::from(stream.channels()) * 2 / 5).max(1);
    let (mut parts, mut peak) = (Vec::new(), 0u16);
    let (mut samples, mut goes_on) = (Vec::new(), true);
    while goes_on {
        if stop.load(Ordering::Relaxed) {
            return Err("it was stopped".into());
        }
        goes_on = stream.read(&mut samples)?;
        let end = match goes_on {
            true => samples.len() / part * part,
            false => samples.len(),
        };
        for part in samples[..end].chunks(part) {
            let sum = part.iter().map(|it| f64::from(*it).powi(2)).sum::<f64>();
            parts.push(sum / part.len() as f64 / 32768f64.powi(2));
            peak = part.iter().map(|it| it.unsigned_abs()).fold(peak, u16::max);
        }
        samples.drain(..end);
    }
    let mean = |parts: &[f64]| parts.iter().sum::<f64>() / parts.len().max(1) as f64;
    parts.retain(|part| *part > 1e-7);
    if parts.is_empty() {
        return Ok(None);
    }
    let limit = mean(&parts) / 10.0;
    parts.retain(|part| *part >= limit);
    let boost = EVEN - 10.0 * mean(&parts).log10();
    // Louder than this, the peaks would be cut off.
    let most = -20.0 * (f64::from(peak) / 32768.0).log10();
    Ok(Some(
        (boost.min(most).clamp(-30.0, 30.0) * 2.0).round() / 2.0,
    ))
}

/// Copies the files into `folder`, with the folders inside, and lets the sounds use the copies.
/// Returns those that could not be copied. They keep their old place.
pub fn copy(
    sounds: &mut [Sound],
    folder: &Path,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Vec<(PathBuf, String)> {
    let mut problems = Vec::new();
    let all = sounds.len();
    for (done, sound) in sounds.iter_mut().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        progress(done, all);
        let from = PathBuf::from(&sound.source);
        if !sound.board.is_empty() || from.starts_with(folder) {
            continue;
        }
        match copy_one(&from, &folder.join(&sound.group)) {
            Ok(to) => sound.source = to.to_string_lossy().into_owned(),
            Err(problem) => problems.push((from, problem)),
        }
    }
    progress(all, all);
    problems
}

fn copy_one(from: &Path, folder: &Path) -> Result<PathBuf, String> {
    let words = |error: std::io::Error| error.to_string();
    fs::create_dir_all(folder).map_err(words)?;
    let mut source = File::open(from).map_err(words)?;
    let (mut target, to) = new_file(from, folder).map_err(words)?;
    if let Err(error) = std::io::copy(&mut source, &mut target) {
        let _ = fs::remove_file(&to);
        return Err(words(error));
    }
    Ok(to)
}

/// Never one that is there already.
fn new_file(like: &Path, folder: &Path) -> std::io::Result<(File, PathBuf)> {
    let stem = like.file_stem().unwrap_or_default().to_string_lossy();
    let end = like.extension().unwrap_or_default().to_string_lossy();
    let mut number = 0;
    loop {
        let to = folder.join(match number {
            0 => format!("{stem}.{end}"),
            number => format!("{stem} ({number}).{end}"),
        });
        match File::create_new(&to) {
            Ok(file) => return Ok((file, to)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    }
}

/// Saves a sound from somebody else in `folder`. Of the name, only the last part counts, and what
/// is no sound is not kept.
pub fn keep(bytes: &[u8], name: &str, folder: &Path) -> Result<PathBuf, String> {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // Windows has more letters that mean something, such as `:`.
    let plain = |letter: char| match letter {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        letter if letter.is_control() => '_',
        letter => letter,
    };
    let last: String = last.trim_start_matches('.').chars().map(plain).collect();
    let last = Path::new(&last);
    if !is_sound(last) || last.file_stem().is_none_or(|stem| stem.len() > 200) {
        return Err(format!("{name:?} is not the name of a sound file"));
    }
    let words = |error: std::io::Error| error.to_string();
    fs::create_dir_all(folder).map_err(words)?;
    let same = folder.join(last);
    if fs::read(&same).is_ok_and(|there| there == bytes) {
        return Ok(same);
    }
    let (mut file, to) = new_file(last, folder).map_err(words)?;
    let written = file.write_all(bytes).map_err(words);
    drop(file);
    let checked = written.and_then(|()| stream::open(&to).map(drop));
    if checked.is_err() {
        let _ = fs::remove_file(&to);
    }
    checked.map(|()| to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::tests::wav;

    #[test]
    fn folders_are_groups() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        fs::create_dir_all(at("jokes/old")).unwrap();
        for name in [
            "02_b.wav",
            "jokes/horn.wav",
            "jokes/old/x.wav",
            ".hidden.wav",
        ] {
            wav(&at(name), 8000, 1, 8000, |_| 1000);
        }
        fs::write(at("broken.mp3"), "no sound").unwrap();
        fs::write(at("notes.txt"), "no sound").unwrap();
        let stop = AtomicBool::new(false);
        let mut last = (0, 0);
        // The same file twice is one sound.
        let paths = [folder.path().to_owned(), at("02_b.wav")];
        let found = collect(&paths, None, &stop, |done, all| last = (done, all));
        let sounds = found.sounds.iter();
        let short: Vec<_> = sounds
            .map(|it| (it.name.as_str(), it.group.as_str()))
            .collect();
        assert_eq!(short, [("b", ""), ("horn", "jokes"), ("x", "jokes/old")]);
        assert_eq!(found.sounds[0].seconds, Some(1.0));
        assert_eq!((found.left_out.len(), last), (1, (4, 4)));

        let copies = tempfile::tempdir().unwrap();
        let mut sounds = found.sounds.clone();
        assert!(copy(&mut sounds, copies.path(), &stop, |_, _| {}).is_empty());
        assert!(copies.path().join("jokes/old/x.wav").is_file());
        let mut again = found.sounds;
        copy(&mut again, copies.path(), &stop, |_, _| {});
        assert!(again[0].source.ends_with("02_b (1).wav"));
    }

    #[test]
    fn quiet_sounds_get_louder() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.wav");
        let stop = AtomicBool::new(false);
        let of = |height: i16| {
            let wave = move |at: u32| if at / 20 % 2 == 0 { height } else { -height };
            // The second half is silent and must not count.
            wav(
                &file,
                8000,
                1,
                16_000,
                |at| if at < 6400 { wave(at) } else { 0 },
            );
            boost(&file, &stop).unwrap()
        };
        assert_eq!(of(0), None);
        assert_eq!(of(4125), Some(0.0));
        assert_eq!(of(2067), Some(6.0));
        assert_eq!(of(32767), Some(-18.0));
    }
}
