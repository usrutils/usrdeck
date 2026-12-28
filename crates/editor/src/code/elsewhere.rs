// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The code as files, for people who like their own editor better.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use usrdeck_core::file::private_folder;

/// What the daemon takes for all texts of an item together.
pub const MOST_BYTES: usize = 512 * 1024;

/// A name and its text.
type Texts = Vec<(String, String)>;

/// When it was written and its size. The clock for files on Windows is slow, so two changes right
/// after each other can have the same time.
type Seen = (SystemTime, u64);

pub struct Files {
    folder: PathBuf,
    /// With what was read last.
    files: Vec<(String, Option<Seen>)>,
}

impl Files {
    /// Writes them into a new folder that only the user can read.
    pub fn write(folder: PathBuf, texts: Texts) -> io::Result<Self> {
        private_folder(&folder)?;
        let mut files = Vec::new();
        for (name, text) in texts {
            let path = folder.join(&name);
            fs::write(&path, text)?;
            files.push((name, changed(&path)));
        }
        Ok(Self { folder, files })
    }

    /// The files that are new since the last time. One that is missing is only on its way: many
    /// editors write a new file and then swap it in.
    pub fn read(&mut self) -> Result<Texts, String> {
        let mut texts = Vec::new();
        for (name, seen) in &mut self.files {
            let path = self.folder.join(&*name);
            let now = changed(&path);
            let Some((_, size)) = now.filter(|_| now != *seen) else {
                continue;
            };
            *seen = now;
            if size > MOST_BYTES as u64 {
                return Err(format!("{name} is too large"));
            }
            let text = fs::read_to_string(&path).map_err(|error| format!("{name}: {error}"))?;
            texts.push((name.clone(), text));
        }
        Ok(texts)
    }

    /// Only what was written here goes away, and the folder when nothing else is in it.
    pub fn remove(self) {
        for (name, _) in &self.files {
            fs::remove_file(self.folder.join(name)).ok();
        }
        fs::remove_dir(&self.folder).ok();
    }
}

fn changed(path: &Path) -> Option<Seen> {
    let data = fs::metadata(path).ok()?;
    Some((data.modified().ok()?, data.len()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn takes_only_what_changed() {
        let folder = std::env::temp_dir().join(format!("usrdeck-code-{}", crate::spot::new_id()));
        let texts = vec![("a".into(), "1".into()), ("b".into(), "2".into())];
        let mut files = Files::write(folder.clone(), texts).unwrap();
        assert_eq!(files.read(), Ok(Vec::new()));
        let write = |name: &str, bytes: &[u8], later: u64| {
            fs::write(folder.join(name), bytes).unwrap();
            let file = fs::File::options()
                .write(true)
                .open(folder.join(name))
                .unwrap();
            file.set_modified(SystemTime::now() + Duration::from_secs(later))
                .unwrap();
        };
        write("b", b"3", 1);
        assert_eq!(files.read(), Ok(vec![("b".into(), "3".into())]));
        assert_eq!(files.read(), Ok(Vec::new()));
        // The same time, but another size.
        let time = fs::metadata(folder.join("b")).unwrap().modified().unwrap();
        fs::write(folder.join("b"), "34").unwrap();
        let file = fs::File::options().write(true).open(folder.join("b"));
        file.unwrap().set_modified(time).unwrap();
        assert_eq!(files.read(), Ok(vec![("b".into(), "34".into())]));
        write("a", &[0xff], 2);
        assert!(files.read().is_err());
        fs::remove_file(folder.join("a")).unwrap();
        assert_eq!(files.read(), Ok(Vec::new()));
        files.remove();
        assert!(!folder.exists());
    }
}
