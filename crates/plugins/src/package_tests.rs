// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::Cursor;

use zip::write::SimpleFileOptions;

use super::*;
use crate::elgato::manifest::PROTECTED;

const A: &str = "com.example.a.sdPlugin";
const MANIFEST: &str = r#"{"Name": "A", "Version": "2.0", "Author": "Somebody",
    "CodePath": "run", "Actions": [{"UUID": "com.example.a.b", "Name": "B"}]}"#;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let name = format!("usrdeck-package-{name}-{}", std::process::id());
        let home = Self(std::env::temp_dir().join(name));
        let _ = fs::remove_dir_all(&home.0);
        fs::create_dir_all(home.0.join("plugins")).unwrap();
        home
    }

    fn unpack(&self, files: &[(&str, &[u8])]) -> Result<Package, String> {
        self.unpack_with(files, Limits::of)
    }

    fn unpack_with(
        &self,
        files: &[(&str, &[u8])],
        limits: fn(PluginKind) -> Limits,
    ) -> Result<Package, String> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            let options = SimpleFileOptions::default();
            archive.start_file(*name, options).unwrap();
            archive.write_all(bytes).unwrap();
        }
        unpack(&self.0, &self.pack(archive), limits)
    }

    fn pack(&self, archive: zip::ZipWriter<Cursor<Vec<u8>>>) -> PathBuf {
        let file = self.0.join("a.streamDeckPlugin");
        fs::write(&file, archive.finish().unwrap().into_inner()).unwrap();
        file
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let items = fs::read_dir(self.0.join(folder));
        let items = items.into_iter().flatten().flatten();
        let mut names: Vec<_> = items
            .map(|item| item.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn is_clean(&self) -> bool {
        self.names("plugins").is_empty() && self.names("drafts").is_empty()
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
    let old = home.0.join("plugins").join(A);
    fs::create_dir(&old).unwrap();
    fs::write(old.join("manifest.json"), MANIFEST.replace("2.0", "1.0")).unwrap();
    fs::write(old.join("old"), "").unwrap();

    let package = home.unpack(&good()).unwrap();
    assert_eq!((&*package.id, &*package.version), ("com.example.a", "2.0"));
    assert_eq!((package.files, package.kind), (3, PluginKind::Elgato));
    let installed = package.installed.as_ref().unwrap();
    assert_eq!(
        (&*installed.version, &*installed.author),
        ("1.0", "Somebody")
    );
    if cfg!(target_os = "linux") {
        assert_eq!(package.problem, None);
    }
    // Nothing changed yet.
    assert!(old.join("old").exists());
    assert_eq!(home.names("plugins"), [A]);
    package.check().unwrap();
    package.put_in_place().unwrap();
    assert!(!old.join("old").exists());
    assert!(old.join("ui/page.html").exists());
    assert_eq!(home.names("plugins"), [A]);
    assert!(home.names("drafts").is_empty());
    remove(&home.0, "com.example.a", PluginKind::Elgato).unwrap();
    assert!(home.is_clean());
}

#[test]
fn a_failed_update_leaves_the_old_version() {
    let home = Home::new("failed");
    home.unpack(&good()).unwrap().put_in_place().unwrap();
    let package = home.unpack(&good()).unwrap();
    // The new files are gone before they get there.
    fs::remove_dir_all(package.folder()).unwrap();
    assert!(package.put_in_place().is_err());
    assert_eq!(home.names("plugins"), [A]);
    assert!(home.0.join("plugins").join(A).join("run").exists());
    assert!(home.names("drafts").is_empty());
}

#[test]
fn nothing_stays_when_nobody_installs_it() {
    let home = Home::new("drop");
    let package = home.unpack(&good()).unwrap();
    assert!(home.names("plugins").is_empty());
    assert_eq!(home.names("drafts").len(), 1);
    drop(package);
    assert!(home.is_clean());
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
        "com.example.a.sdPlugin/lpt¹.txt",
        "com.example.a.sdPlugin/a.",
        "com.example.a.sdPlugin/a ",
        "com.example.a.sdPlugin/./a",
        "com.example.a.sdPlugin//a",
        // The same as another one on Windows.
        "com.example.a.sdPlugin/RUN",
        "com.example.a.sdPlugin/UI/other.html",
        "com.example.b.sdPlugin/a",
        "readme.txt",
    ] {
        let mut files = good();
        files.push((bad, b""));
        assert!(home.unpack(&files).is_err(), "{bad}");
        assert!(home.is_clean(), "{bad}");
    }
    assert_eq!(home.names(""), ["a.streamDeckPlugin", "drafts", "plugins"]);
    assert!(home.unpack(&[]).is_err());
    fs::write(home.0.join("text"), "text").unwrap();
    assert!(read(&home.0, &home.0.join("text")).is_err());
}

#[test]
fn a_plugin_has_a_limit() {
    let home = Home::new("limits");
    let few = |_| Limits {
        files: 2,
        bytes: 1000,
    };
    let small = |_| Limits {
        files: 3,
        bytes: 100,
    };
    let enough = |_| Limits {
        files: 3,
        bytes: 1000,
    };
    assert!(home.unpack_with(&good(), few).is_err());
    assert!(home.unpack_with(&good(), small).is_err());
    assert!(home.unpack_with(&good(), enough).is_ok());
    assert!(home.is_clean());
}

#[test]
fn links_are_refused() {
    let home = Home::new("links");
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    archive
        .start_file("a.usrdeckweb/widget.toml", options)
        .unwrap();
    archive.write_all(b"name = 'A'").unwrap();
    archive
        .add_symlink("a.usrdeckweb/index.html", "/etc/passwd", options)
        .unwrap();
    let problem = read(&home.0, &home.pack(archive)).unwrap_err();
    assert!(problem.contains("links"), "{problem}");
    assert!(home.is_clean());
    #[cfg(unix)]
    {
        let folder = home.0.join("a.usrdeckweb");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("widget.toml"), "name = 'A'").unwrap();
        std::os::unix::fs::symlink("/etc", folder.join("etc")).unwrap();
        assert!(read(&home.0, &folder).unwrap_err().contains("links"));
        assert!(home.is_clean());
    }
}

#[test]
fn native_plugins_and_widgets_come_from_folders_and_files() {
    let home = Home::new("own");
    let text = "name = 'Moon'\nversion = '1'\nauthor = 'Somebody'\ndescription = 'Light'\n\
        wants = ['system']";
    let files: [(&str, &[u8]); 2] = [
        ("moon.usrdeckweb/widget.toml", text.as_bytes()),
        ("moon.usrdeckweb/index.html", b"<p>"),
    ];
    let package = home.unpack(&files).unwrap();
    assert_eq!((&*package.id, package.kind), ("moon", PluginKind::Web));
    assert_eq!((&*package.name, &*package.description), ("Moon", "Light"));
    assert_eq!(package.wants, [Permission::System]);
    package.put_in_place().unwrap();
    assert_eq!(home.names("plugins"), ["moon.usrdeckweb"]);

    // The same name can only have one kind.
    let folder = home.0.join("moon.usrdeck");
    let script = "#!/bin/sh\nexit\n";
    fs::create_dir_all(folder.join(".git")).unwrap();
    fs::write(folder.join(".git/config"), "").unwrap();
    fs::write(folder.join("run.sh"), script).unwrap();
    fs::write(
        folder.join("plugin.toml"),
        "name = 'Moon'\ncommand = ['./run.sh']",
    )
    .unwrap();
    let problem = read(&home.0, &folder).unwrap_err();
    assert!(problem.contains("Remove it first"), "{problem}");
    remove(&home.0, "moon", PluginKind::Web).unwrap();
    let package = read(&home.0, &folder).unwrap();
    assert_eq!((package.kind, package.files), (PluginKind::Native, 2));
    drop(package);
    assert!(home.is_clean());

    fs::write(folder.join("plugin.toml"), "name = 'Moon'").unwrap();
    assert!(read(&home.0, &folder).is_err());
    let taken: [(&str, &[u8]); 1] = [("web.usrdeckweb/widget.toml", text.as_bytes())];
    assert!(home.unpack(&taken).unwrap_err().contains("taken"));
}

#[test]
fn protected_plugins_are_known_before_they_are_installed() {
    let home = Home::new("protected");
    let noise = noise(2000);
    let mut manifest = good();
    manifest[0].1 = &noise;
    assert_eq!(home.unpack(&manifest).unwrap_err(), PROTECTED);

    let script = MANIFEST.replace("\"run\"", "\"run.js\"");
    let files = |code| {
        [
            ("com.example.a.sdPlugin/manifest.json", script.as_bytes()),
            ("com.example.a.sdPlugin/run.js", code),
        ]
    };
    assert_eq!(home.unpack(&files(&noise)).unwrap_err(), PROTECTED);
    assert!(home.unpack(&files("let ä = 1;\n".as_bytes())).is_ok());

    // A mistake is no protection.
    manifest[0].1 = b"{";
    let problem = home.unpack(&manifest).unwrap_err();
    assert!(problem.starts_with("manifest.json"), "{problem}");
    assert!(home.is_clean());
}

#[test]
fn what_changed_since_the_question_counts() {
    let home = Home::new("late");
    let (first, second) = (home.unpack(&good()).unwrap(), home.unpack(&good()).unwrap());
    first.check().unwrap();
    first.put_in_place().unwrap();
    assert!(second.check().is_err());
}

#[test]
fn an_old_version_comes_back_after_a_crash() {
    let home = Home::new("crash");
    let old = home.0.join("drafts/1/old");
    fs::create_dir_all(old.join(A)).unwrap();
    clean(&home.0);
    assert_eq!(home.names("drafts/1/old"), [A]);
    recover(&home.0);
    assert_eq!(home.names("plugins"), [A]);
    // The next time there is one, so this one stays where it is.
    fs::create_dir_all(old.join(A)).unwrap();
    recover(&home.0);
    assert_eq!(home.names("drafts/1/old"), [A]);
}
