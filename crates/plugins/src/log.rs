// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! One log file for each plugin, in `logs/` of the state folder.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use usrdeck_core::paths;

use crate::limits::Pace;

/// Then the file starts again, and the old one gets the ending `.old`.
const MAX_FILE: u64 = 1024 * 1024;
const MAX_LINE: usize = 2000;

#[derive(Clone)]
pub struct Log(Arc<Inner>);

struct Inner {
    path: PathBuf,
    file: Mutex<Option<(File, u64)>>,
}

impl Log {
    pub fn new(id: &str) -> Self {
        Self(Arc::new(Inner {
            path: paths::state().join("logs").join(format!("{id}.log")),
            file: Mutex::new(None),
        }))
    }

    /// Does not fail: a full disk must not stop a plugin.
    pub fn add(&self, text: &str) {
        let mut file = self.0.file.lock().unwrap_or_else(PoisonError::into_inner);
        if file.is_none() {
            *file = self.open();
        }
        let line: String = text.trim_end().chars().take(MAX_LINE).collect();
        let line = line.replace(|c: char| c.is_control() && c != '\t', " ") + "\n";
        if let Some((open, size)) = file.as_mut() {
            let _ = open.write_all(line.as_bytes());
            *size += line.len() as u64;
            if *size > MAX_FILE {
                *file = None;
                let _ = fs::rename(&self.0.path, self.0.path.with_extension("log.old"));
            }
        }
    }

    fn open(&self) -> Option<(File, u64)> {
        fs::create_dir_all(self.0.path.parent()?).ok()?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0.path)
            .ok()?;
        let size = file.metadata().map_or(0, |info| info.len());
        Some((file, size))
    }

    /// Writes down everything that comes out of a pipe, on a thread of its own.
    pub fn follow(&self, pipe: impl Read + Send + 'static) {
        let log = self.clone();
        let mut pipe = BufReader::new(pipe);
        thread::spawn(move || {
            let mut pace = Pace::new();
            let mut line = Vec::new();
            loop {
                line.clear();
                match (&mut pipe).take(8 * 1024).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        log.add(&String::from_utf8_lossy(&line));
                        pace.wait(count);
                    }
                }
            }
        });
    }
}
