// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The installed programs, from their desktop files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: String,
    /// A line for the shell.
    pub command: String,
    pub icon: Option<PathBuf>,
}

/// By name. Reads some hundred files, so not on the thread of the window.
pub fn list() -> Vec<Program> {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let home = PathBuf::from(var("HOME"));
    let data = match var("XDG_DATA_HOME") {
        own if own.is_empty() => home.join(".local/share"),
        own => own.into(),
    };
    let mut folders = vec![data];
    match var("XDG_DATA_DIRS") {
        all if all.is_empty() => {
            folders.extend(["/usr/local/share".into(), "/usr/share".into()]);
        }
        all => folders.extend(all.split(':').map(PathBuf::from)),
    }
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].map(var);
    let locale = locale.iter().find(|name| !name.is_empty());
    let system = System {
        folders,
        path: std::env::split_paths(&var("PATH")).collect(),
        languages: languages(locale.map_or("", String::as_str)),
        desktops: var("XDG_CURRENT_DESKTOP")
            .split(':')
            .map(Into::into)
            .collect(),
        theme: icon_theme(&home),
        home,
    };
    system.programs()
}

/// `de_AT.UTF-8` is `de_AT`, then `de`.
fn languages(locale: &str) -> Vec<String> {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let short = name.split('_').next().unwrap_or_default();
    let mut all = vec![name.to_string(), short.to_string()];
    all.dedup();
    all.retain(|name| !name.is_empty());
    all
}

/// What KDE or GTK use.
fn icon_theme(home: &Path) -> Option<String> {
    let config = home.join(".config");
    let files = [
        ("kdeglobals", "Icons", "Theme"),
        ("gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name"),
    ];
    files.into_iter().find_map(|(file, group, key)| {
        let text = fs::read_to_string(config.join(file)).ok()?;
        entries(&text, group).remove(key)
    })
}

/// The lines of one group. The first of two with the same key counts.
fn entries(text: &str, group: &str) -> HashMap<String, String> {
    let mut all = HashMap::new();
    let mut is_inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            is_inside = name == group;
        } else if is_inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            let entry = all.entry(key.trim_end().to_string());
            entry.or_insert_with(|| value.trim_start().to_string());
        }
    }
    all
}

struct System {
    /// With `applications` and `icons` inside. The first ones win.
    folders: Vec<PathBuf>,
    path: Vec<PathBuf>,
    languages: Vec<String>,
    desktops: Vec<String>,
    theme: Option<String>,
    home: PathBuf,
}

impl System {
    fn programs(&self) -> Vec<Program> {
        let icons = self.icons();
        let mut known = HashSet::new();
        let mut programs = Vec::new();
        for folder in &self.folders {
            let folder = folder.join("applications");
            let mut files = Vec::new();
            desktop_files(&folder, 0, &mut files);
            for file in files {
                let id = file.strip_prefix(&folder).unwrap_or(&file);
                // A file of the user hides one of the system, also when it only says `Hidden`.
                if known.insert(id.to_string_lossy().replace('/', "-")) {
                    let text = fs::read_to_string(&file).unwrap_or_default();
                    programs.extend(self.program(&text, &icons));
                }
            }
        }
        programs
            .sort_by_cached_key(|program| (program.name.to_lowercase(), program.command.clone()));
        programs.dedup();
        programs
    }

    fn program(&self, text: &str, icons: &HashMap<String, PathBuf>) -> Option<Program> {
        let entry = entries(text, "Desktop Entry");
        let get = |key: &str| entry.get(key).map(String::as_str).unwrap_or_default();
        let is_here = |key: &str| {
            let mut names = get(key).split(';');
            names.any(|name| self.desktops.iter().any(|here| here == name))
        };
        let is_shown = get("Type") == "Application"
            && get("NoDisplay") != "true"
            && get("Hidden") != "true"
            && (get("OnlyShowIn").is_empty() || is_here("OnlyShowIn"))
            && !is_here("NotShowIn")
            && (get("TryExec").is_empty() || self.finds(&unescape(get("TryExec"))));
        if !is_shown {
            return None;
        }
        let mut own = self.languages.iter();
        let name = own.find_map(|language| entry.get(&format!("Name[{language}]")));
        let name = unescape(name.map_or(get("Name"), String::as_str));
        let mut command = self.command(&unescape(get("Exec")));
        if name.is_empty() || command.is_empty() {
            return None;
        }
        if get("Terminal") == "true" {
            // Without this there is no way to know the terminal of the user.
            if !self.finds("xdg-terminal-exec") {
                return None;
            }
            command = format!("xdg-terminal-exec {command}");
        }
        let icon = unescape(get("Icon"));
        let icon = if icon.starts_with('/') {
            Some(PathBuf::from(icon)).filter(|path| is_picture(path) && path.is_file())
        } else {
            let name = icon.strip_suffix(".png").or(icon.strip_suffix(".svg"));
            icons.get(name.unwrap_or(&icon)).cloned()
        };
        Some(Program {
            name,
            command,
            icon,
        })
    }

    /// Without the places for files, such as `%U`, and the marks that Flatpak puts around them.
    fn command(&self, exec: &str) -> String {
        let words = exec.split_whitespace();
        let words = words.filter(|word| !matches!(*word, "@@" | "@@u"));
        let words = words.filter(|word| {
            let mut letters = word.trim_matches('"').chars();
            let is_place =
                letters.next() == Some('%') && letters.next().is_some_and(|it| it != '%');
            !(is_place && letters.next().is_none())
        });
        let command = words.collect::<Vec<_>>().join(" ").replace("%%", "%");
        // One word can also be a file, which would be opened and not started.
        let is_word = !command.is_empty() && !command.contains(' ');
        if is_word && (command.contains('/') || self.home.join(&command).exists()) {
            let path = Path::new(&command);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let is_usual = self.find(&name).is_some_and(|found| found == path);
            if is_usual && !self.home.join(&*name).exists() {
                return name.into_owned();
            }
            return format!("env {command}");
        }
        command
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        let is_program = |path: &PathBuf| {
            let info = fs::metadata(path);
            info.is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        };
        self.path
            .iter()
            .map(|folder| folder.join(name))
            .find(is_program)
    }

    /// A path stays itself when it is joined.
    fn finds(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The best picture for each name, from the theme of the user and those behind it.
    fn icons(&self) -> HashMap<String, PathBuf> {
        let mut roots = vec![self.home.join(".icons")];
        roots.extend(self.folders.iter().map(|folder| folder.join("icons")));
        let mut themes: Vec<String> = self.theme.iter().cloned().collect();
        let mut ix = 0;
        while let Some(theme) = themes.get(ix).filter(|_| ix < 16) {
            let files = roots
                .iter()
                .map(|root| root.join(theme).join("index.theme"));
            let text = files
                .filter_map(|file| fs::read_to_string(file).ok())
                .next();
            let behind = entries(&text.unwrap_or_default(), "Icon Theme").remove("Inherits");
            for name in behind.unwrap_or_default().split(',').map(str::trim) {
                if !name.is_empty() && !themes.iter().any(|theme| theme == name) {
                    themes.push(name.into());
                }
            }
            ix += 1;
        }
        themes.retain(|theme| theme != "hicolor");
        themes.push("hicolor".into());
        let mut icons = HashMap::new();
        for theme in themes {
            let mut best: HashMap<String, (u32, PathBuf)> = HashMap::new();
            for root in &roots {
                let theme = root.join(&theme);
                for outer in folders_in(&theme) {
                    // `48x48/apps` in most themes, `apps/48` in Breeze.
                    let inner = if outer.ends_with("apps") {
                        folders_in(&outer)
                    } else {
                        vec![outer.join("apps")]
                    };
                    for folder in inner {
                        let size = size_of(&folder);
                        take_icons(&folder, size, &mut best);
                    }
                }
            }
            for (name, (_, path)) in best {
                icons.entry(name).or_insert(path);
            }
        }
        let mut rest = HashMap::new();
        for folder in &self.folders {
            take_icons(&folder.join("pixmaps"), 0, &mut rest);
        }
        for (name, (_, path)) in rest {
            icons.entry(name).or_insert(path);
        }
        icons
    }
}

fn desktop_files(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|end| end == "desktop") {
            files.push(path);
        } else if depth < 3 && path.is_dir() {
            desktop_files(&path, depth + 1, files);
        }
    }
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    paths.filter(|path| path.is_dir()).collect()
}

/// `48x48/apps`, `apps/48` and `48x48@2x/apps`. What fits every size is the largest.
fn size_of(folder: &Path) -> u32 {
    let parts = folder
        .iter()
        .rev()
        .take(2)
        .map(|part| part.to_string_lossy());
    let sizes = parts.filter_map(|part| {
        if part == "scalable" {
            return Some(1024);
        }
        let digits = part.split(|letter: char| !letter.is_ascii_digit()).next()?;
        digits.parse::<u32>().ok()
    });
    sizes.max().unwrap_or_default()
}

fn is_picture(path: &Path) -> bool {
    path.extension()
        .is_some_and(|end| end == "svg" || end == "png")
}

fn take_icons(folder: &Path, size: u32, best: &mut HashMap<String, (u32, PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned());
        let Some(name) = name.filter(|_| is_picture(&path)) else {
            continue;
        };
        if best.get(&name).is_none_or(|(old, _)| *old < size) {
            best.insert(name, (size, path));
        }
    }
}

fn unescape(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            plain.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => plain.push(' '),
            Some('n') => plain.push('\n'),
            Some('t') => plain.push('\t'),
            Some('r') => plain.push('\r'),
            Some('\\') | None => plain.push('\\'),
            Some(other) => plain.extend(['\\', other]),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let folder = format!("usrdeck-programs-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn program(&self, path: &str) {
            self.write(path, "");
            let mode = fs::Permissions::from_mode(0o755);
            fs::set_permissions(self.0.join(path), mode).unwrap();
        }

        fn system(&self) -> System {
            System {
                folders: vec![self.0.join("own"), self.0.join("share")],
                path: vec![self.0.join("bin")],
                languages: languages("de_AT.UTF-8"),
                desktops: vec!["KDE".into()],
                theme: Some("Mine".into()),
                home: self.0.join("home"),
            }
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry(name: &str, more: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName={name}\n{more}\n[Desktop Action new]\nName=New\nExec=no\n"
        )
    }

    #[test]
    fn finds_what_a_menu_shows() {
        let place = Place::new("menu");
        let apps = |name: &str| format!("share/applications/{name}.desktop");
        place.write(&apps("web"), &entry("Web", "Name[de]=Netz\nExec=web %U"));
        place.write(
            &apps("kde/files"),
            &entry("Files", "Exec=files --new-window %u"),
        );
        place.write(&apps("gone"), &entry("Gone", "Exec=gone"));
        place.write(
            "own/applications/gone.desktop",
            "[Desktop Entry]\nHidden=true\n",
        );
        for (name, more) in [
            ("quiet", "NoDisplay=true"),
            ("gnome", "OnlyShowIn=GNOME;"),
            ("not-here", "NotShowIn=XFCE;KDE;"),
            ("missing", "TryExec=missing"),
            ("text", "Terminal=true"),
        ] {
            place.write(&apps(name), &entry(name, &format!("Exec={name}\n{more}")));
        }
        let found = |place: &Place| {
            let programs = place.system().programs().into_iter();
            let pairs = programs.map(|program| (program.name, program.command));
            pairs.collect::<Vec<_>>()
        };
        let pair = |name: &str, command: &str| (name.to_string(), command.to_string());
        let mut expected = vec![pair("Files", "files --new-window"), pair("Netz", "web")];
        assert_eq!(found(&place), expected);
        place.program("bin/xdg-terminal-exec");
        expected.push(pair("text", "xdg-terminal-exec text"));
        assert_eq!(found(&place), expected);
    }

    #[test]
    fn commands_are_lines_for_the_shell() {
        let place = Place::new("commands");
        place.program("bin/usual");
        place.write("home/music/a", "");
        let system = place.system();
        let usual = place.0.join("bin/usual").to_string_lossy().into_owned();
        for (exec, command) in [
            ("app %F", "app"),
            (r#"app "%f""#, "app"),
            ("app --at 100%% %i", "app --at 100%"),
            (r#""/opt/My App/app" %U"#, r#""/opt/My App/app""#),
            (
                "flatpak run --file-forwarding org.a @@u %U @@",
                "flatpak run --file-forwarding org.a",
            ),
            ("env A=1 app", "env A=1 app"),
            (usual.as_str(), "usual"),
            ("/opt/app", "env /opt/app"),
            // There is a folder with this name.
            ("music", "env music"),
        ] {
            assert_eq!(system.command(exec), command);
        }
        assert_eq!(unescape(r"a\sb\\c"), r"a b\c");
    }

    #[test]
    fn the_largest_icon_of_the_first_theme_wins() {
        let place = Place::new("icons");
        let icons = |path: &str| format!("share/icons/{path}");
        place.write(
            &icons("Mine/index.theme"),
            "[Icon Theme]\nInherits=Other,hicolor\n",
        );
        for path in [
            "Mine/16x16/apps/web.svg",
            "Mine/64x64/apps/web.svg",
            "Mine/64x64/places/web.svg",
            "Other/apps/48/files.svg",
            "Other/apps/16/files.svg",
            "Other/apps/48/web.svg",
            "hicolor/scalable/apps/web.svg",
            "hicolor/256x256/apps/game.png",
            "hicolor/scalable/apps/game.xpm",
        ] {
            place.write(&icons(path), "");
        }
        place.write("share/pixmaps/old.png", "");
        let found = place.system().icons();
        let has = |name: &str, path: &str| {
            assert_eq!(found[name], place.0.join("share").join(path), "{name}");
        };
        has("web", "icons/Mine/64x64/apps/web.svg");
        has("files", "icons/Other/apps/48/files.svg");
        has("game", "icons/hicolor/256x256/apps/game.png");
        has("old", "pixmaps/old.png");
    }

    #[test]
    fn languages_get_less_exact() {
        assert_eq!(languages("de_AT.UTF-8"), ["de_AT", "de"]);
        assert_eq!(languages("C"), ["C"]);
        assert!(languages("").is_empty());
    }

    /// `cargo test -p usrdeck programs_of_this -- --ignored --nocapture`
    #[test]
    #[ignore = "depends on the computer"]
    fn programs_of_this_computer() {
        let start = std::time::Instant::now();
        let programs = list();
        println!("{} programs in {:?}", programs.len(), start.elapsed());
        for program in programs {
            println!(
                "{} | {} | {:?}",
                program.name, program.command, program.icon
            );
        }
    }
}
