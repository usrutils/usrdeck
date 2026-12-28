// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::Cursor;

use zip::write::SimpleFileOptions;

use super::*;

const A: &str = "com.example.a.sdPlugin";
const MANIFEST: &str = r#"{"Name": "A", "Version": "2.0", "Author": "Somebody",
    "CodePath": "run", "Actions": [{"UUID": "com.example.a.b", "Name": "B"}]}"#;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let name = format!("usrdeck-package-{name}-{}", std::process::id());
        let home = Self(std::env::temp_dir().join(name));
        let _ = fs::remove_dir_all(&home.0);
        fs::create_dir_all(home.root()).unwrap();
        home
    }

    fn root(&self) -> PathBuf {
        self.0.join("plugins")
    }

    fn unpack(&self, files: &[(&str, &[u8])]) -> Result<Package, String> {
        self.unpack_with(files, &LIMITS)
    }

    fn unpack_with(&self, files: &[(&str, &[u8])], limits: &Limits) -> Result<Package, String> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            let options = SimpleFileOptions::default();
            archive.start_file(*name, options).unwrap();
            archive.write_all(bytes).unwrap();
        }
        let file = self.0.join("a.streamDeckPlugin");
        fs::write(&file, archive.finish().unwrap().into_inner()).unwrap();
        unpack_to(&self.root(), &file, limits)
    }

    /// The names in the plugin folder.
    fn names(&self) -> Vec<String> {
        let items = fs::read_dir(self.root()).unwrap().flatten();
        let mut names: Vec<_> = items
            .map(|item| item.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn good() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("com.example.a.sdPlugin/manifest.json", MANIFEST.as_bytes()),
        ("com.example.a.sdPlugin/run", b"#!/bin/sh\n"),
        ("com.example.a.sdPlugin\\ui\\page.html", b"<p>"),
    ]
}

/// Bytes without any order, as encrypted files have them.
fn noise(count: usize) -> Vec<u8> {
    let mut state = 1_u32;
    let next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    std::iter::repeat_with(next).take(count).collect()
}

#[test]
fn a_plugin_replaces_its_old_version() {
    let home = Home::new("replace");
    let old = home.root().join(A);
    fs::create_dir(&old).unwrap();
    fs::write(old.join("manifest.json"), MANIFEST.replace("2.0", "1.0")).unwrap();
    fs::write(old.join("old"), "").unwrap();

    let package = home.unpack(&good()).unwrap();
    assert_eq!((&*package.id, &*package.version), ("com.example.a", "2.0"));
    assert_eq!(package.installed.as_deref(), Some("1.0"));
    if cfg!(target_os = "linux") {
        assert_eq!(package.problem, None);
    }
    // Nothing changed yet.
    assert!(old.join("old").exists());
    let draft = package.hand_over();
    let folder = check(&home.root(), &draft, |_| false).unwrap();
    assert_eq!(folder, A);
    swap(&home.root(), &draft, &folder).unwrap();
    assert!(!old.join("old").exists());
    assert!(old.join("ui/page.html").exists());
    assert_eq!(home.names(), [A]);
}

#[test]
fn nothing_stays_when_nobody_installs_it() {
    let home = Home::new("drop");
    drop(home.unpack(&good()).unwrap());
    assert!(home.names().is_empty());
}

#[test]
fn files_stay_in_their_folder() {
    let home = Home::new("paths");
    for bad in [
        "../outside",
        "/outside",
        "com.example.a.sdPlugin/../../outside",
        "com.example.a.sdPlugin\\..\\..\\outside",
        "com.example.a.sdPlugin/C:/outside",
        "com.example.a.sdPlugin/nul.txt",
        "com.example.a.sdPlugin/COM1",
        "com.example.a.sdPlugin/a.",
        "com.example.b.sdPlugin/a",
        "readme.txt",
    ] {
        let mut files = good();
        files.push((bad, b""));
        assert!(home.unpack(&files).is_err(), "{bad}");
        assert!(home.names().is_empty(), "{bad}");
    }
    assert_eq!(fs::read_dir(&home.0).unwrap().count(), 2);
    assert!(home.unpack(&[]).is_err());
    fs::write(home.0.join("text"), "text").unwrap();
    assert!(unpack_to(&home.root(), &home.0.join("text"), &LIMITS).is_err());
}

#[test]
fn a_plugin_has_a_limit() {
    let home = Home::new("limits");
    let (files, bytes) = (3, 200);
    assert!(
        home.unpack_with(&good(), &Limits { files: 2, bytes })
            .is_err()
    );
    assert!(
        home.unpack_with(&good(), &Limits { files, bytes: 100 })
            .is_err()
    );
    let files = good();
    let small = Limits {
        files: 3,
        bytes: 1000,
    };
    assert!(home.unpack_with(&files, &small).is_ok());
}

#[test]
fn protected_plugins_are_known_before_they_are_installed() {
    let home = Home::new("protected");
    let noise = noise(2000);
    let mut manifest = good();
    manifest[0].1 = &noise;
    assert_eq!(home.unpack(&manifest).unwrap_err(), manifest::PROTECTED);

    let script = MANIFEST.replace("\"run\"", "\"run.js\"");
    let files = |code| {
        [
            ("com.example.a.sdPlugin/manifest.json", script.as_bytes()),
            ("com.example.a.sdPlugin/run.js", code),
        ]
    };
    assert_eq!(
        home.unpack(&files(&noise)).unwrap_err(),
        manifest::PROTECTED
    );
    assert!(home.unpack(&files("let ä = 1;\n".as_bytes())).is_ok());

    // A mistake is no protection.
    manifest[0].1 = b"{";
    let problem = home.unpack(&manifest).unwrap_err();
    assert!(problem.starts_with("manifest.json"), "{problem}");
    assert!(home.names().is_empty());
}

#[test]
fn only_drafts_are_installed() {
    let home = Home::new("drafts");
    let draft = home.unpack(&good()).unwrap().hand_over();
    let root = home.root();
    for bad in ["", ".", "..", ".new-", ".new-../x", ".new-1", A] {
        assert!(check(&root, bad, |_| false).is_err(), "{bad}");
    }
    assert!(check(&root, &draft, |id| id == "com.example.a").is_err());
    fs::write(root.join(&draft).join("other"), "").unwrap();
    assert!(check(&root, &draft, |_| false).is_err());
}
