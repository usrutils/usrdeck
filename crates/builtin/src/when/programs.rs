// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Which programs run, from the names of all processes. Nothing of it is kept or passed on
//! except whether a program that somebody asked for is among them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Everything is read again after so many looks, because a process can become another program.
const AGAIN: u32 = 30;
/// The system cuts longer names of processes.
const LONGEST: usize = 15;
/// They start the program that comes after them.
const STARTERS: [&str; 14] = [
    "bash", "bun", "deno", "env", "java", "mono", "node", "nohup", "perl", "python", "python3",
    "ruby", "sh", "wine",
];
/// Many programs live here, so it says nothing that two are in the same one.
const SHARED: [&str; 5] = ["bin", "sbin", "lib", "lib64", "libexec"];

struct Process {
    /// In small letters: of the file, of what started it, and of the app.
    names: Vec<String>,
    folder: Option<PathBuf>,
    /// It was new at the last look, and may have become its program only after that.
    is_young: bool,
}

/// What somebody looks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    name: String,
    /// Where the program really is, if that is a folder of its own.
    folder: Option<PathBuf>,
}

pub struct Programs {
    root: PathBuf,
    running: HashMap<u32, Process>,
    looks: u32,
}

/// The last part of a path in small letters.
pub fn base(text: &str) -> String {
    let name = text.trim_matches(['"', '\'']).trim_end_matches('/');
    name.rsplit('/').next().unwrap_or(name).to_lowercase()
}

impl Wanted {
    /// From a line for the shell, as the list of the installed programs has it, or a name. None
    /// if there is nothing in it.
    pub fn new(line: &str) -> Option<Self> {
        let mut words = line
            .split_whitespace()
            .skip_while(|word| base(word) == "env" || word.contains('=') && !word.starts_with('/'));
        let first = words.next()?;
        if base(first) == "flatpak" {
            let mut rest = words.skip_while(|word| *word != "run").skip(1);
            let app = rest.find(|word| !word.starts_with('-'));
            return Some(Self {
                name: app.map_or_else(|| "flatpak".into(), base),
                folder: None,
            });
        }
        let first = first.trim_matches(['"', '\'']);
        let file = if first.contains('/') {
            Some(PathBuf::from(first))
        } else {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut all = std::env::split_paths(&path).map(|folder| folder.join(first));
            all.find(|file| file.is_file())
        };
        let file = file.and_then(|file| fs::canonicalize(file).ok());
        Some(Self {
            name: base(first),
            folder: file.and_then(|file| own_folder(&file)),
        })
        .filter(|wanted| !wanted.name.is_empty())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn is(&self, process: &Process) -> bool {
        let is_named = |name: &String| {
            *name == self.name || name.len() == LONGEST && self.name.starts_with(name.as_str())
        };
        process.names.iter().any(is_named) || self.folder.is_some() && self.folder == process.folder
    }
}

/// The folder of a file, if only one program is in it.
fn own_folder(file: &Path) -> Option<PathBuf> {
    let folder = file.parent()?;
    let name = folder.file_name()?.to_str()?;
    (!SHARED.contains(&name)).then(|| folder.to_owned())
}

/// The name of the app in the group that desktops start it in, such as
/// `app-gnome-org.gnome.Maps-123.scope`, `app-org.kde.kate@0123.service` or
/// `app-flatpak-org.gimp.GIMP-123.scope`.
fn app_of(groups: &str) -> Option<String> {
    let last = groups.lines().last()?.rsplit('/');
    let unit = last.into_iter().find(|part| part.starts_with("app-"))?;
    let (unit, kind) = unit.rsplit_once('.')?;
    let unit = unit.strip_prefix("app-")?;
    let unit = match kind {
        "scope" => unit.rsplit_once('-')?.0,
        _ => unit.split('@').next()?,
    };
    // It may begin with the name of the desktop.
    let unit = unit.rsplit_once('-').map_or(unit, |(_, app)| app);
    let mut name = unit.replace("\\x2d", "-").to_lowercase();
    if let Some(short) = name.strip_suffix(".desktop") {
        name.truncate(short.len());
    }
    Some(name)
}

fn read(folder: &Path) -> Option<Process> {
    let line = fs::read(folder.join("cmdline")).ok()?;
    let mut words = line
        .split(|byte| *byte == 0)
        .map(String::from_utf8_lossy)
        .filter(|word| !word.is_empty());
    // Processes that have ended, and those of the system itself, have none.
    let first = words.next()?;
    let mut names = vec![base(first.split(' ').next().unwrap_or(&first))];
    if STARTERS.contains(&names[0].as_str()) {
        let script = words.find(|word| !word.starts_with('-'));
        names.extend(script.map(|script| base(&script)));
    }
    let file = fs::read_link(folder.join("exe")).ok();
    if let Some(file) = &file {
        let name = file.to_string_lossy();
        // It was updated while it runs.
        names.push(base(name.trim_end_matches(" (deleted)")));
    }
    if let Ok(name) = fs::read_to_string(folder.join("comm")) {
        names.push(name.trim().to_lowercase());
    }
    if let Ok(groups) = fs::read_to_string(folder.join("cgroup")) {
        names.extend(app_of(&groups));
    }
    names.sort_unstable();
    names.dedup();
    Some(Process {
        names,
        folder: file.and_then(|file| own_folder(&file)),
        is_young: true,
    })
}

impl Programs {
    pub fn new() -> Self {
        Self::of(Path::new("/proc"))
    }

    fn of(root: &Path) -> Self {
        Self {
            root: root.into(),
            running: HashMap::new(),
            looks: 0,
        }
    }

    /// Reads only what is new, and what may have changed.
    pub fn look(&mut self) {
        let is_full = self.looks.is_multiple_of(AGAIN);
        self.looks = self.looks.wrapping_add(1);
        let mut old = std::mem::take(&mut self.running);
        for entry in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(number) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            let known = old.remove(&number);
            let process = match known {
                Some(process) if !process.is_young && !is_full => Some(process),
                Some(_) => read(&entry.path()).map(|process| Process {
                    is_young: false,
                    ..process
                }),
                None => read(&entry.path()),
            };
            if let Some(process) = process {
                self.running.insert(number, process);
            }
        }
    }

    pub fn is_open(&self, wanted: &Wanted) -> bool {
        self.running.iter().any(|(number, process)| {
            // One that has ended stays in the list without a command line until its parent looks.
            let line = || fs::read(self.root.join(format!("{number}/cmdline")));
            wanted.is(process) && line().is_ok_and(|line| !line.is_empty())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::process::Command;
    use std::time::Duration;

    fn named(name: &str) -> Wanted {
        Wanted {
            name: name.into(),
            folder: None,
        }
    }

    #[test]
    fn a_line_for_the_shell_names_a_program() {
        let name = |line: &str| Wanted::new(line).map(|wanted| wanted.name);
        assert_eq!(name("Firefox"), Some("firefox".into()));
        assert_eq!(
            name("env GDK_SCALE=2 /opt/x/Thing --new"),
            Some("thing".into())
        );
        assert_eq!(
            name("/usr/bin/flatpak run --branch=stable --command=gimp org.gimp.GIMP"),
            Some("org.gimp.gimp".into())
        );
        assert_eq!(name("  "), None);
    }

    #[test]
    fn desktops_name_the_app() {
        let app = |unit: &str| app_of(&format!("0::/user.slice/app.slice/{unit}\n"));
        let wanted = |name: &str| Some(name.to_owned());
        assert_eq!(app("app-org.kde.kate@01ab.service"), wanted("org.kde.kate"));
        assert_eq!(
            app("app-gnome-org.gnome.Maps-12.scope"),
            wanted("org.gnome.maps")
        );
        assert_eq!(
            app("app-google\\x2dchrome@01ab.service/more.scope"),
            wanted("google-chrome")
        );
        assert_eq!(app("session.slice"), None);
    }

    /// A folder like `/proc` with processes of our own.
    #[test]
    fn finds_programs_by_all_of_their_names() {
        let root = std::env::temp_dir().join(format!("usrdeck-programs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let add = |number: &str, line: &str, name: &str, file: &str| {
            let folder = root.join(number);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("cmdline"), line.replace(' ', "\0")).unwrap();
            fs::write(folder.join("comm"), format!("{name}\n")).unwrap();
            let link = folder.join("exe");
            let _ = fs::remove_file(&link);
            symlink(file, link).unwrap();
        };
        add(
            "10",
            "python3 -u /usr/bin/Tool",
            "python3",
            "/usr/bin/python3.14",
        );
        add("11", "/opt/app/real --x", "real", "/opt/app/real (deleted)");
        add("12", "", "gone", "/usr/bin/gone");
        add("13", "a", "a-very-long-nam", "/usr/bin/other");
        let mut programs = Programs::of(&root);
        programs.look();
        let is_open = |programs: &Programs, name: &str| programs.is_open(&named(name));
        for name in ["tool", "python3", "real", "a-very-long-name"] {
            assert!(is_open(&programs, name), "{name}");
        }
        assert!(!is_open(&programs, "gone") && !is_open(&programs, "a-very"));
        let folder = Some("/opt/app".into());
        assert!(programs.is_open(&Wanted {
            folder,
            ..named("starter")
        }));

        // A shell becomes a program a moment after it started.
        add("14", "sh", "sh", "/usr/bin/sh");
        programs.look();
        add("14", "game", "game", "/usr/games/game");
        fs::remove_dir_all(root.join("11")).unwrap();
        programs.look();
        assert!(is_open(&programs, "game") && !is_open(&programs, "real"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sees_a_real_program_come_and_go() {
        let mut programs = Programs::new();
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        // The kernel tells its command line only a moment later.
        let start = std::time::Instant::now();
        let is_known = |programs: &Programs| {
            let own = programs.running.get(&child.id());
            own.is_some_and(|own| own.names.contains(&"sleep".into()))
        };
        while !is_known(&programs) {
            assert!(start.elapsed() < Duration::from_secs(5));
            programs.look();
        }
        child.kill().unwrap();
        // It ends a moment later.
        let start = std::time::Instant::now();
        let mut alone = programs.running.remove(&child.id()).into_iter();
        programs.running.clear();
        programs
            .running
            .extend(alone.by_ref().map(|own| (child.id(), own)));
        while programs.is_open(&named("sleep")) {
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        // Nobody took notice of its end yet.
        for _ in 0..AGAIN {
            programs.look();
        }
        assert!(!programs.running.contains_key(&child.id()));
        child.wait().unwrap();
    }

    /// `cargo test --release -p usrdeck-builtin -- --ignored --nocapture cost_of`
    #[test]
    #[ignore = "only measures"]
    fn cost_of_a_look() {
        let mut children: Vec<_> = (0..1000)
            .map(|_| Command::new("sleep").arg("60").spawn().unwrap())
            .collect();
        let mut programs = Programs::new();
        let wanted: Vec<_> = (0..20).map(|n| named(&format!("program-{n}"))).collect();
        // Of this thread in nanoseconds, which the load of the computer does not change.
        let used = || -> u64 {
            let text = fs::read_to_string("/proc/thread-self/schedstat").unwrap();
            text.split(' ').next().unwrap().parse().unwrap()
        };
        let start = used();
        const LOOKS: u32 = 60;
        for _ in 0..LOOKS {
            programs.look();
            assert!(!wanted.iter().any(|wanted| programs.is_open(wanted)));
        }
        let each: Duration = Duration::from_nanos(used() - start) / LOOKS;
        println!(
            "{} processes, {each:?} for each look",
            programs.running.len()
        );
        for child in &mut children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
