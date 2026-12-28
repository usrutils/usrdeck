// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Installs a plugin from a file, and then a newer version.

mod support;

use std::fs::File;
use std::io::Write;
use std::path::Path;

use support::{Bench, home};
use usrdeck_plugins::package::unpack;

fn pack(file: &Path, version: &str) {
    let mut archive = zip::ZipWriter::new(File::create(file).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let name = "com.example.new.sdPlugin/manifest.json";
    archive.start_file(name, options).unwrap();
    let text = format!(
        r#"{{"Name": "New", "Version": "{version}", "CodePath": "run",
            "Actions": [{{"UUID": "com.example.new.a", "Name": "A"}}]}}"#
    );
    archive.write_all(text.as_bytes()).unwrap();
    archive.finish().unwrap();
}

#[test]
fn a_file_becomes_a_plugin() {
    let home = home("install");
    let file = home.join("new.streamDeckPlugin");
    let mut bench = Bench::start(home);
    let versions = |bench: &Bench| {
        let list = bench.host.list();
        let own = list.iter().filter(|info| info.id == "com.example.new");
        own.map(|info| info.version.clone()).collect::<Vec<_>>()
    };
    for (old, new) in [(None, "1.0"), (Some("1.0"), "2.0")] {
        pack(&file, new);
        let package = unpack(&file).unwrap();
        assert_eq!(package.installed.as_deref(), old);
        let draft = package.hand_over();
        assert!(versions(&bench).iter().all(|version| version != new));
        bench.host.install(&draft).unwrap();
        assert_eq!(versions(&bench), [new]);
        assert!(bench.host.install(&draft).is_err());
        assert_eq!(versions(&bench), [new]);
    }
    bench.host.remove("com.example.new").unwrap();
    assert!(versions(&bench).is_empty());
    assert!(
        !bench
            .home
            .join("data/plugins/com.example.new.sdPlugin")
            .exists()
    );
    assert!(bench.host.remove("com.example.new").is_err());
}
