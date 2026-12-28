// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! How usrdeck keeps its own files. Each says in `format` which form it has, and in `app` which
//! usrdeck wrote it. A file from a newer usrdeck is never replaced. docs/reference/settings.md
//! lists all files.

pub mod kinds;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

/// Turns the content of one format into the next one.
pub type Step = fn(Value) -> Result<Value, String>;

/// One kind of file.
pub struct Kind {
    pub format: u32,
    /// The first one is for files from before they had a format.
    steps: &'static [Step],
    /// Only the user can read it, and it is never a link.
    is_private: bool,
    /// The content has a `format` of its own, because it is also sent over the socket.
    has_format: bool,
    /// Files without a format had names that others chose, and one of them can be `format`.
    is_free: bool,
    /// It can be large, and nobody edits it by hand.
    is_compact: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    /// It is there and stays as it is.
    Unreadable(String),
    /// From a newer usrdeck. It stays as it is.
    Newer(String),
    Broken(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Missing => to.write_str("there is no such file"),
            Self::Unreadable(text) => to.write_str(text),
            Self::Newer(app) if app.is_empty() => {
                to.write_str("it is from a newer version of usrdeck, so it is left alone")
            }
            Self::Newer(app) => write!(
                to,
                "it is from a newer version of usrdeck, {app}, so it is left alone"
            ),
            Self::Broken(text) => write!(to, "it is broken: {text}"),
        }
    }
}

impl std::error::Error for Problem {}

#[derive(Serialize)]
struct Stamped<'a, T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<u32>,
    app: String,
    #[serde(flatten)]
    content: &'a T,
}

/// Only what says how to go on.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    format: Value,
    app: Value,
}

impl Kind {
    /// Does not compile when a step is missing.
    const fn new(format: u32, steps: &'static [Step]) -> Self {
        assert!(steps.len() == format as usize);
        Self {
            format,
            steps,
            is_private: false,
            has_format: false,
            is_free: false,
            is_compact: false,
        }
    }

    const fn private(mut self) -> Self {
        self.is_private = true;
        self
    }

    const fn with_own_format(mut self) -> Self {
        self.has_format = true;
        self
    }

    const fn with_free_names(mut self) -> Self {
        self.is_free = true;
        self
    }

    const fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    /// The format, 0 for files from before there was one.
    fn format_of(&self, head: &Head) -> Result<u32, Problem> {
        if self.is_free && !(head.format.is_u64() && head.app.is_string()) {
            return Ok(0);
        }
        let format = match &head.format {
            Value::Null => 0,
            format => format
                .as_u64()
                .ok_or_else(|| Problem::Broken("its format is not a number".into()))?,
        };
        match u32::try_from(format) {
            Ok(format) if format <= self.format => Ok(format),
            _ => {
                let app = head.app.as_str().unwrap_or_default();
                let app = app.chars().filter(|letter| !letter.is_control());
                Err(Problem::Newer(app.take(40).collect()))
            }
        }
    }

    /// For files that are not JSON.
    pub fn open<T: DeserializeOwned>(&self, mut value: Value) -> Result<T, Problem> {
        let get = |key| value.get(key).cloned().unwrap_or_default();
        let (format, app) = (get("format"), get("app"));
        let format = self.format_of(&Head { format, app })?;
        if let Some(content) = value
            .as_object_mut()
            .filter(|_| format > 0 || !self.is_free)
        {
            content.remove("format");
            content.remove("app");
        }
        for step in &self.steps[format as usize..] {
            value = step(value).map_err(Problem::Broken)?;
        }
        if let Some(content) = value.as_object_mut().filter(|_| self.has_format) {
            content.insert("format".into(), self.format.into());
        }
        serde_json::from_value(value).map_err(|error| Problem::Broken(error.to_string()))
    }

    pub fn parse<T: DeserializeOwned>(&self, bytes: &[u8]) -> Result<T, Problem> {
        let value =
            serde_json::from_slice(bytes).map_err(|error| Problem::Broken(error.to_string()))?;
        self.open(value)
    }

    pub fn load<T: DeserializeOwned>(&self, path: &Path) -> Result<T, Problem> {
        self.parse(&read(path)?)
    }

    /// The content with its format and the version of usrdeck. It has to have named fields.
    pub fn stamp<'a, T: Serialize>(&self, content: &'a T) -> impl Serialize + use<'a, T> {
        Stamped {
            format: (!self.has_format).then_some(self.format),
            app: crate::version::version(env!("CARGO_PKG_VERSION")),
            content,
        }
    }

    pub fn to_text(&self, content: &impl Serialize) -> Result<String, String> {
        let content = self.stamp(content);
        let text = if self.is_compact {
            serde_json::to_string(&content)
        } else {
            serde_json::to_string_pretty(&content)
        };
        let mut text = text.map_err(|error| error.to_string())?;
        text.push('\n');
        Ok(text)
    }

    /// Replaces the file, but not one that a newer usrdeck wrote or that cannot be read. The text
    /// for people has no path in it.
    pub fn save(&self, path: &Path, content: &impl Serialize) -> Result<(), String> {
        self.check(path).map_err(|problem| problem.to_string())?;
        write(path, self.to_text(content)?.as_bytes(), self.is_private)
            .map_err(|error| error.to_string())
    }

    /// Deletes the file, but not one of a newer usrdeck.
    pub fn remove(&self, path: &Path) -> Result<(), String> {
        self.check(path).map_err(|problem| problem.to_string())?;
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }

    /// Whether the file may be replaced. A broken one may.
    fn check(&self, path: &Path) -> Result<(), Problem> {
        let bytes = match read(path) {
            Err(Problem::Missing) => return Ok(()),
            read => read?,
        };
        // Lists are from before there was a format.
        let head = serde_json::from_slice::<Head>(&bytes).unwrap_or_default();
        match self.format_of(&head) {
            Err(problem @ Problem::Newer(_)) => Err(problem),
            _ => Ok(()),
        }
    }
}

pub fn read(path: &Path) -> Result<Vec<u8>, Problem> {
    fs::read(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Problem::Missing,
        _ => Problem::Unreadable(format!("cannot read it: {error}")),
    })
}

/// Makes a file that is not there yet. Only the user can read a private one.
pub fn create(path: &Path, is_private: bool) -> io::Result<File> {
    system::create(path, is_private)
}

/// Makes a folder with its parents, or takes one that belongs to the user. Nobody else may look
/// into it.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    system::private_folder(folder)
}

/// Whether it is a file of the user, not a link, that nobody else can change.
pub fn is_only_ours(path: &Path) -> io::Result<bool> {
    system::is_only_ours(path)
}

/// Replaces a file as a whole, so that a crash or a full disk leaves the old one. Makes the
/// folder too.
pub fn write(path: &Path, content: &[u8], is_private: bool) -> io::Result<()> {
    // Some people keep their settings elsewhere and have a link here.
    let linked = path.canonicalize().ok().filter(|_| !is_private);
    let path = linked.as_deref().unwrap_or(path);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    // One from a crash could have other rights, or be a link.
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let result = create(&new, is_private)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()
        })
        .and_then(|()| system::replace(&new, path));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};
    use std::path::PathBuf;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Content {
        number: u32,
    }

    /// Format 0 had a text, format 1 had `old`.
    const KIND: Kind = Kind::new(
        2,
        &[
            |value| Ok(json!({"old": value["text"]})),
            |value| {
                let text = value["old"].as_str().ok_or("no text")?;
                let number: u32 = text.parse().map_err(|_| "no number")?;
                Ok(json!({"number": number}))
            },
        ],
    );

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            let folder = std::env::temp_dir().join(format!("usrdeck-file-{name}-{id}"));
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn old_files_go_through_all_steps() {
        let all = [
            r#"{"text":"7"}"#,
            r#"{"format":0,"text":"7"}"#,
            r#"{"format":1,"app":"1-r","old":"7"}"#,
            r#"{"format":2,"app":"1-r","number":7}"#,
        ];
        for text in all {
            let read = KIND.parse::<Content>(text.as_bytes());
            assert_eq!(read, Ok(Content { number: 7 }), "{text}");
        }
        for text in ["", "[]", r#"{"format":"2","number":7}"#, r#"{"text":"x"}"#] {
            let read = KIND.parse::<Content>(text.as_bytes());
            assert!(matches!(read, Err(Problem::Broken(_))), "{text}");
        }
    }

    #[test]
    fn a_newer_file_stays() {
        let folder = Folder::new("newer");
        let path = folder.0.join("inside/a.json");
        assert_eq!(KIND.load::<Content>(&path), Err(Problem::Missing));
        KIND.save(&path, &Content { number: 7 }).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        let app = crate::version::version(env!("CARGO_PKG_VERSION"));
        assert_eq!(value, json!({"format": 2, "app": app, "number": 7}));
        assert_eq!(KIND.load(&path), Ok(Content { number: 7 }));

        for newer in [
            r#"{"format":3,"app":"99-rwx","anything":[]}"#,
            r#"{"format":99999999999,"app":"99-rwx"}"#,
        ] {
            fs::write(&path, newer).unwrap();
            let problem = Problem::Newer("99-rwx".into());
            assert_eq!(KIND.load::<Content>(&path), Err(problem));
            let error = KIND.save(&path, &Content { number: 8 }).unwrap_err();
            assert!(error.contains("newer version of usrdeck, 99-rwx"));
            assert!(KIND.remove(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), newer);
        }
        fs::write(&path, "[[\"a\",\"A\"]]").unwrap();
        KIND.save(&path, &Content { number: 8 }).unwrap();
        KIND.remove(&path).unwrap();
        KIND.remove(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn names_of_others_are_no_format() {
        const FREE: Kind = Kind::new(1, &[|value| Ok(json!({"values": value}))]).with_free_names();
        #[derive(Serialize, Deserialize)]
        struct Values {
            values: Map<String, Value>,
        }
        let old = json!({"format": 40, "app": 3});
        let read: Values = FREE.parse(old.to_string().as_bytes()).unwrap();
        assert_eq!(Value::Object(read.values.clone()), old);
        let again: Values = FREE.parse(FREE.to_text(&read).unwrap().as_bytes()).unwrap();
        assert_eq!(again.values, read.values);
    }

    #[test]
    fn only_our_own_private_files_count() {
        let folder = Folder::new("private");
        let place = folder.0.join("a/b");
        // Also one that is there already.
        private_folder(&place).unwrap();
        private_folder(&place).unwrap();
        let path = place.join("file");
        write(&path, b"1", true).unwrap();
        assert!(is_only_ours(&path).unwrap());
        assert!(!is_only_ours(&place).unwrap());
        let missing = is_only_ours(&place.join("no")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        write(&path, b"2", true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"2");
        fs::write(&place, b"").unwrap_err();
        private_folder(&path).unwrap_err();
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_private_and_links_stay() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("links");
        let (path, link) = (folder.0.join("a"), folder.0.join("b"));
        write(&path, b"1", true).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::os::unix::fs::symlink(&path, &link).unwrap();
        write(&link, b"2", false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"2");
        // A private one replaces the link.
        write(&link, b"3", true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"2");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 2);
    }
}
