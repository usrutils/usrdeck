// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of pictures in SQLite. The files are what counts: without the list, only the
//! original names and the times are lost.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior, params};
use usrdeck_core::file::kinds::PICTURES;
use usrdeck_core::version::version as shown;

use crate::store::Picture;

const FILE: &str = "index.sqlite";
/// Zero is a new file.
const VERSION: i64 = PICTURES as i64;

pub struct Index(Connection);

impl Index {
    /// Opens the list and brings it in line with the files.
    pub fn open(folder: &Path, files: &BTreeMap<String, Found>) -> Result<Self, String> {
        let path = folder.join(FILE);
        let open = || -> rusqlite::Result<Self> {
            let mut index = Self::try_open(&path)?;
            index.follow(files)?;
            Ok(index)
        };
        open()
            .or_else(|error| {
                // Another program is writing, or the disk is full. A new list would not help.
                let code = error.sqlite_error_code();
                if !matches!(
                    code,
                    None | Some(
                        rusqlite::ErrorCode::NotADatabase
                            | rusqlite::ErrorCode::DatabaseCorrupt
                            | rusqlite::ErrorCode::Unknown
                    )
                ) {
                    return Err(error);
                }
                let aside = folder.join(format!("{FILE}.broken"));
                let _ = std::fs::rename(&path, aside);
                let _ = std::fs::remove_file(folder.join(format!("{FILE}-journal")));
                open()
            })
            .map_err(|error| format!("cannot open {}: {error}", path.display()))
    }

    fn try_open(path: &Path) -> rusqlite::Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        let version = |connection: &Connection| {
            connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
        };
        let found = version(&connection)?;
        if found > VERSION {
            // It is left alone. Only the names and the times are missing then.
            connection = Connection::open_in_memory()?;
        }
        if found != VERSION {
            let change = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Another program can have made the table in the meantime.
            if version(&change)? != VERSION {
                change.execute_batch(&format!(
                    "DROP TABLE IF EXISTS pictures;
                     CREATE TABLE pictures (
                         hash TEXT PRIMARY KEY,
                         original TEXT NOT NULL,
                         width INTEGER NOT NULL,
                         height INTEGER NOT NULL,
                         size INTEGER NOT NULL,
                         added INTEGER NOT NULL,
                         used INTEGER NOT NULL
                     ) WITHOUT ROWID;
                     PRAGMA user_version = {VERSION};"
                ))?;
            }
            change.commit()?;
        }
        // Who wrote it, only for people.
        connection.execute_batch("CREATE TABLE IF NOT EXISTS about (app TEXT NOT NULL)")?;
        let app = shown(env!("CARGO_PKG_VERSION"));
        let is_ours = "SELECT EXISTS (SELECT 1 FROM about WHERE app = ?1)";
        if !connection.query_row(is_ours, [&app], |row| row.get::<_, bool>(0))? {
            let change = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            change.execute("DELETE FROM about", [])?;
            change.execute("INSERT INTO about VALUES (?1)", [&app])?;
            change.commit()?;
        }
        Ok(Self(connection))
    }

    fn follow(&mut self, files: &BTreeMap<String, Found>) -> rusqlite::Result<()> {
        let known = self.all()?;
        let change = self.0.transaction()?;
        for gone in known.iter().filter(|it| !files.contains_key(it.hash())) {
            change.execute("DELETE FROM pictures WHERE hash = ?1", [gone.hash()])?;
        }
        for (hash, file) in files {
            if known.iter().any(|picture| picture.hash() == hash) {
                continue;
            }
            let (width, height) = image::image_dimensions(&file.path).unwrap_or_default();
            change.execute(
                "INSERT OR IGNORE INTO pictures VALUES (?1, '', ?2, ?3, ?4, ?5, ?5)",
                params![hash, width, height, file.size as i64, file.changed],
            )?;
        }
        change.commit()
    }

    pub fn all(&self) -> rusqlite::Result<Vec<Picture>> {
        let mut all = self.0.prepare(
            "SELECT hash, original, width, height, size, added, used FROM pictures
             ORDER BY added DESC, hash",
        )?;
        let rows = all.query_map([], |row| {
            Ok(Picture {
                name: format!("image:{}", row.get::<_, String>(0)?),
                original: row.get(1)?,
                width: row.get(2)?,
                height: row.get(3)?,
                size: row.get::<_, i64>(4)?.max(0) as u64,
                added: row.get(5)?,
                used: row.get(6)?,
            })
        })?;
        rows.collect()
    }

    /// Keeps the first name that a picture came with.
    pub fn add(&self, hash: &str, original: &str, now: i64) -> rusqlite::Result<()> {
        self.0.execute(
            "UPDATE pictures SET used = ?3,
                 original = CASE original WHEN '' THEN ?2 ELSE original END
             WHERE hash = ?1",
            params![hash, original, now],
        )?;
        Ok(())
    }

    pub fn mark_used<'a>(
        &mut self,
        hashes: impl Iterator<Item = &'a str>,
        now: i64,
    ) -> rusqlite::Result<()> {
        let change = self.0.transaction()?;
        for hash in hashes {
            change.execute(
                "UPDATE pictures SET used = ?2 WHERE hash = ?1",
                params![hash, now],
            )?;
        }
        change.commit()
    }

    pub fn remove(&self, hash: &str) -> rusqlite::Result<()> {
        self.0
            .execute("DELETE FROM pictures WHERE hash = ?1", [hash])?;
        Ok(())
    }
}

/// A file in the folder.
pub struct Found {
    pub path: PathBuf,
    pub size: u64,
    pub changed: i64,
}
