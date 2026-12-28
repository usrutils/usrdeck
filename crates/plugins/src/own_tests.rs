// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use super::*;

struct Stage {
    home: PathBuf,
    folders: Folders,
}

impl Stage {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("usrdeck-own-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let folders = open(&home);
        Self { home, folders }
    }

    /// Like after a new start of usrdeck.
    fn again(&mut self, own: &Own) -> State {
        self.folders = open(&self.home);
        self.folders.settle(own, false)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.join("plugins").join(name)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn open(home: &Path) -> Folders {
    Folders::new(home.join("plugins"), home.join("plugin-folders.json"))
}

fn radio(version: &str) -> Own {
    Own {
        id: "radio".into(),
        name: "Radio \"One\"".into(),
        version: version.into(),
        description: "Plays".into(),
        icon: "<svg/>".into(),
        apis: vec![Api {
            name: "tune".into(),
            note: "Changes the station".into(),
        }],
        program: "/proc/self/exe".into(),
        arguments: Vec::new(),
        starts_programs: false,
        leftovers: Vec::new(),
    }
}

#[test]
fn a_new_plugin_gets_a_folder_that_reads_like_any_other() {
    let mut stage = Stage::new("new");
    let own = radio("1");
    assert_eq!(stage.folders.settle(&own, false), State::Here);
    let text = fs::read_to_string(stage.path("radio.usrdeck/plugin.toml")).unwrap();
    let file: toml::Table = text.parse().unwrap();
    assert_eq!(file["name"].as_str(), Some("Radio \"One\""));
    assert_eq!(file["api"][0]["name"].as_str(), Some("tune"));
    assert_eq!(stage.again(&own), State::Here);
}

#[test]
fn what_the_user_removed_stays_away() {
    let mut stage = Stage::new("removed");
    let own = radio("1");
    // From a list of an older version.
    assert_eq!(stage.folders.settle(&own, true), State::Removed);
    assert!(!stage.path("radio.usrdeck").exists());
    stage.folders.restore(&own).unwrap();
    // The folder counts more than the list.
    assert_eq!(stage.folders.settle(&own, true), State::Here);

    // By hand, and also when a new version comes.
    fs::remove_dir_all(stage.path("radio.usrdeck")).unwrap();
    assert_eq!(stage.again(&own), State::Removed);
    assert_eq!(stage.again(&radio("2")), State::Removed);
    stage.folders.restore(&own).unwrap();
    stage.folders.remove(&own).unwrap();
    assert!(!stage.path("radio.usrdeck.old").exists());
    assert_eq!(stage.again(&own), State::Removed);
}

#[test]
fn an_update_renews_only_what_nobody_changed() {
    let mut stage = Stage::new("update");
    stage.folders.settle(&radio("1"), false);
    assert_eq!(stage.again(&radio("2")), State::Here);
    let file = stage.path("radio.usrdeck/plugin.toml");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("version = \"2\""));

    fs::write(&file, text.replace("Plays", "Mine")).unwrap();
    assert_eq!(stage.again(&radio("2")), State::Changed);
    assert_eq!(stage.again(&radio("3")), State::Changed);
    assert!(fs::read_to_string(&file).unwrap().contains("Mine"));

    // Stopped after the old folder was gone and before the new one was there.
    let own = radio("3");
    stage.folders.restore(&own).unwrap();
    fs::rename(
        stage.path("radio.usrdeck"),
        stage.path(".radio.usrdeck.new"),
    )
    .unwrap();
    assert_eq!(stage.again(&own), State::Here);
    assert!(stage.path("radio.usrdeck").exists());
}

#[test]
fn changed_folders_are_kept_under_numbers() {
    let mut stage = Stage::new("old");
    let own = radio("1");
    for (count, name) in ["old", "old-2", "old-3"].into_iter().enumerate() {
        stage.folders.restore(&own).unwrap();
        fs::write(stage.path("radio.usrdeck/more"), name).unwrap();
        assert_eq!(stage.folders.settle(&own, false), State::Changed);
        // Both ways keep it.
        if count == 1 {
            stage.folders.remove(&own).unwrap();
        } else {
            stage.folders.restore(&own).unwrap();
        }
        let more = stage.path(&format!("radio.usrdeck.{name}/more"));
        assert_eq!(fs::read_to_string(more).unwrap(), name);
    }
    let first = stage.path("radio.usrdeck.old/more");
    assert_eq!(fs::read_to_string(first).unwrap(), "old");
}

#[test]
fn a_folder_of_somebody_else_is_not_ours() {
    let mut stage = Stage::new("foreign");
    let own = radio("1");
    fs::create_dir_all(stage.path("radio.usrdeck")).unwrap();
    assert_eq!(stage.folders.settle(&own, false), State::Changed);
    fs::remove_dir(stage.path("radio.usrdeck")).unwrap();

    // Links need a permission on Windows.
    #[cfg(unix)]
    {
        // A link can point to the right files now and to others later.
        stage.folders.restore(&own).unwrap();
        let there = stage.home.join("there");
        fs::rename(stage.path("radio.usrdeck"), &there).unwrap();
        std::os::unix::fs::symlink(&there, stage.path("radio.usrdeck")).unwrap();
        assert_eq!(stage.again(&own), State::Changed);
        stage.folders.restore(&own).unwrap();
        assert!(there.join("plugin.toml").exists());
        assert_eq!(stage.again(&own), State::Here);
    }
}
