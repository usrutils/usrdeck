// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Makes and changes soundboards. The work is done by `usrdeck-soundboard`, like in the window.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};
use usrdeck_core::action::{ActionInfo, Field};
use usrdeck_core::ipc::Call;
use usrdeck_core::model::{DeckInfo, Profile};
use usrdeck_core::paths;
use usrdeck_core::soundboard::{Colors, Made, Names, Options, Order, Sound, SoundInfo};
use usrdeck_pictures::Store;
use usrdeck_soundboard::{self as board, Place, Report};

use crate::cli::{
    Cli, CreateSoundboard, OnPage, SoundOrder, SoundPress, SoundboardCommand, SoundboardOptions,
    Sounds,
};
use crate::client::Client;
use crate::session::{PageAt, Session, find, page_of};
use crate::{Problem, print, values};

const ACTION: &str = "soundboard/play";

pub fn soundboard(
    cli: &Cli,
    client: &mut Client,
    command: &SoundboardCommand,
) -> Result<(), Problem> {
    match command {
        SoundboardCommand::Create(create) => new(cli, client, create),
        SoundboardCommand::List => list(cli, client),
        SoundboardCommand::Add { soundboard, sounds } => {
            let (mut new, left_out) = collect(client, sounds)?;
            let mut session = Session::open(client)?;
            let (profile, made) = wanted(&session, soundboard)?;
            if made.options.evens_out {
                measure(&mut new)?;
            }
            let (profile, id) = (profile.clone(), made.id.clone());
            let deck = deck(&session)?;
            let (profile, report) = board::add(&profile, &id, &deck, new)?;
            session.save(profile)?;
            tell(cli, &report, left_out, None)
        }
        SoundboardCommand::Change {
            soundboard,
            options,
        } => {
            let mut session = Session::open(client)?;
            let (profile, made) = wanted(&session, soundboard)?;
            let (mut profile, id) = (profile.clone(), made.id.clone());
            let deck = deck(&session)?;
            let mut new = made.options.clone();
            apply(&mut new, options, &session.actions()?)?;
            if new.evens_out {
                let made = profile.soundboards.iter_mut().find(|made| made.id == id);
                for placed in made.into_iter().flat_map(|made| &mut made.sounds) {
                    measure(std::slice::from_mut(&mut placed.sound))?;
                }
            }
            let (profile, report) = board::change(&profile, &id, &deck, new)?;
            session.save(profile)?;
            tell(cli, &report, 0, None)
        }
    }
}

fn new(cli: &Cli, client: &mut Client, create: &CreateSoundboard) -> Result<(), Problem> {
    let (mut sounds, left_out) = collect(client, &create.sounds)?;
    if sounds.is_empty() {
        return Err("there are no sounds in this".into());
    }
    let mut session = Session::open(client)?;
    let deck = deck(&session)?;
    let mut options = Options {
        paging: Some(board::usual_paging(&deck)),
        ..Options::default()
    };
    apply(&mut options, &create.options, &session.actions()?)?;
    if options.evens_out {
        measure(&mut sounds)?;
    }
    let name = create.name.clone().unwrap_or_else(|| name(&create.sounds));
    let is_new = !create.to_page && create.folder.is_none() && !create.free;
    if is_new {
        if create.profile.is_some() || create.page.is_some() {
            return Err("--profile and --page need --to-page, --folder or --free".into());
        }
        let (profile, report) = board::new_profile(&name, &deck, options, sounds)?;
        if !create.dry_run {
            session.save(profile.clone())?;
        }
        return tell(cli, &report, left_out, Some(&profile));
    }
    let at = OnPage {
        profile: create.profile.clone(),
        page: create.page.clone(),
        pinned: false,
    };
    let (ix, page) = session.page(&at)?;
    let profile = &session.profiles[ix];
    let page = match page {
        PageAt::Page(_) => page_of(profile, page).id.clone(),
        PageAt::Pinned => unreachable!("nobody can ask for it"),
    };
    let place = match create.folder {
        Some(key) => Place::Folder { page, key: key - 1 },
        None if create.free => Place::Free { page },
        None => Place::Pages,
    };
    let (profile, report) = board::create(profile, &name, &deck, options, sounds, place)?;
    if !create.dry_run {
        session.save(profile)?;
    }
    tell(cli, &report, left_out, None)
}

fn list(cli: &Cli, client: &mut Client) -> Result<(), Problem> {
    let session = Session::open(client)?;
    let all = session.profiles.iter();
    let all = all.flat_map(|profile| profile.soundboards.iter().map(move |made| (profile, made)));
    let (mut values, mut lines) = (Vec::new(), Vec::new());
    for (profile, made) in all {
        let (sounds, pages) = (made.sounds.len(), made.pages.len());
        values.push(json!({
            "id": made.id, "name": made.name, "profile": profile.id,
            "sounds": sounds, "pages": pages, "options": made.options,
        }));
        let what = format!("{sounds} sounds, {pages} pages, in {}", profile.name);
        lines.push(format!("{}  {}  {what}", made.id, made.name));
    }
    print(cli, &Value::Array(values), &lines.join("\n"))
}

fn wanted<'a>(session: &'a Session, wanted: &str) -> Result<(&'a Profile, &'a Made), Problem> {
    let all = session.profiles.iter();
    let all = all.flat_map(|profile| profile.soundboards.iter().map(move |made| (profile, made)));
    let all: Vec<_> = all.collect();
    find(&all, wanted, "soundboard", |(_, made)| {
        (&made.id, &made.name)
    })
    .copied()
}

fn deck(session: &Session) -> Result<DeckInfo, Problem> {
    let deck = session.status.layout().cloned();
    deck.ok_or_else(|| "no deck is plugged in, so nobody knows how many keys there are".into())
}

/// That of the first folder or the plugin.
fn name(sounds: &Sounds) -> String {
    let path = sounds.paths.first().map(|path| match path.is_dir() {
        true => path.as_path(),
        false => path.parent().unwrap_or(path),
    });
    // `.` has no name of its own.
    let path = path.map(|path| path.canonicalize().unwrap_or_else(|_| path.to_owned()));
    let name = path.as_deref().and_then(Path::file_name);
    let name = name.map(|name| name.to_string_lossy().into_owned());
    let plugin = || sounds.from.clone().unwrap_or_default();
    let name = name.unwrap_or_else(plugin);
    match name.is_empty() {
        true => "Soundboard".into(),
        false => name,
    }
}

/// The sounds, and how many files were left out. The command starts again when somebody has saved
/// the profile in between, and must not copy or read everything a second time.
fn collect(client: &mut Client, from: &Sounds) -> Result<(Vec<Sound>, usize), Problem> {
    static DONE: OnceLock<(Vec<Sound>, usize)> = OnceLock::new();
    if let Some(done) = DONE.get() {
        return Ok(done.clone());
    }
    let all = match &from.from {
        Some(plugin) => (of_plugin(client, plugin)?, 0),
        None => of_files(from)?,
    };
    Ok(DONE.get_or_init(|| all).clone())
}

fn of_plugin(client: &mut Client, plugin: &str) -> Result<Vec<Sound>, Problem> {
    let board = plugin.to_owned();
    let sounds: Vec<SoundInfo> = client.get(Call::Sounds { board })?;
    let sound = |sound: SoundInfo| Sound {
        board: plugin.into(),
        source: sound.id,
        name: sound.name,
        group: sound.group,
        picture: sound.picture,
        seconds: sound.seconds,
        ..Sound::default()
    };
    Ok(sounds.into_iter().map(sound).collect())
}

fn of_files(from: &Sounds) -> Result<(Vec<Sound>, usize), Problem> {
    // The daemon does not know the folder that this runs in.
    let whole = |path: &PathBuf| {
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        match path.exists() {
            true => Ok(path),
            false => Err(format!("{} is not there", path.display())),
        }
    };
    let whole: Result<Vec<PathBuf>, String> = from.paths.iter().map(whole).collect();
    let whole = whole?;
    let stop = AtomicBool::new(false);
    let store = Store::default();
    let mut found = board::collect(&whole, Some(&store), &stop, |_, _| {});
    for (path, problem) in &found.left_out {
        eprintln!("usrdeckctl: left out {}: {problem}", path.display());
    }
    if from.copy {
        let folder = paths::data().join("sounds");
        let problems = board::copy(&mut found.sounds, &folder, &stop, |_, _| {});
        if let Some((path, problem)) = problems.first() {
            return Err(format!("cannot copy {}: {problem}", path.display()).into());
        }
    }
    Ok((found.sounds, found.left_out.len()))
}

/// Only those that nobody has measured yet.
fn measure(sounds: &mut [Sound]) -> Result<(), Problem> {
    let stop = AtomicBool::new(false);
    let new = sounds.iter_mut();
    for sound in new.filter(|it| it.board.is_empty() && it.boost.is_none()) {
        match board::boost(Path::new(&sound.source), &stop) {
            Ok(boost) => sound.boost = boost,
            Err(problem) => eprintln!("usrdeckctl: {problem}"),
        }
    }
    Ok(())
}

fn apply(
    options: &mut Options,
    with: &SoundboardOptions,
    actions: &[ActionInfo],
) -> Result<(), Problem> {
    if let Some(order) = with.order {
        options.order = match order {
            SoundOrder::Name => Order::Name,
            SoundOrder::Folder => Order::Folder,
            SoundOrder::Date => Order::Date,
            SoundOrder::Added => Order::Added,
        };
    }
    if let Some(keys) = &with.keys {
        options.keys = keys_from(keys)?;
    }
    if let Some(from_tags) = with.names_from_tags {
        options.names = if from_tags { Names::Tags } else { Names::File };
    }
    match with.color.as_deref() {
        None => {}
        Some("none") => options.colors = Colors::None,
        Some("folder") => options.colors = Colors::ByGroup,
        Some(color) => {
            let color = values::color(color);
            let color = color.ok_or("a color is #rrggbb, folder or none")?;
            options.colors = Colors::One(color);
        }
    }
    match with.icon.as_deref() {
        None => {}
        Some("none") => options.icon = None,
        Some(icon) => options.icon = Some(icon.into()),
    }
    options.pages_by_group = with.pages_by_folder.unwrap_or(options.pages_by_group);
    options.covers = with.covers.unwrap_or(options.covers);
    options.hide_title = with.hide_titles.unwrap_or(options.hide_title);
    options.evens_out = with.even.unwrap_or(options.evens_out);
    if let Some(press) = with.press {
        let press = match press {
            SoundPress::Again => "again",
            SoundPress::Stop => "stop",
            SoundPress::OnTop => "on-top",
            SoundPress::Hold => "hold",
        };
        options.settings.insert("press".into(), json!(press));
    }
    if let Some(volume) = with.volume {
        options.settings.insert("volume".into(), json!(volume));
    }
    let info = actions.iter().find(|info| info.id == ACTION);
    let fields: &[Field] = info.map_or(&[], |info| &info.fields);
    for pair in &with.set {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| format!("{pair} is not NAME=VALUE"))?;
        // These are what makes one sound different from the next.
        if matches!(key, "board" | "file") || key.starts_with("sound_") {
            return Err(format!("{key} is different for each sound").into());
        }
        let field = fields.iter().find(|field| field.key == key);
        let field = field.ok_or_else(|| format!("{ACTION} has no setting {key}"))?;
        let value = values::value(field, value)?;
        options.settings.insert(key.into(), value);
    }

    if with.no_paging {
        options.paging = None;
        return Ok(());
    }
    let has_new = [
        with.previous,
        with.next,
        with.number,
        with.back,
        with.stop,
        with.dial,
    ];
    if has_new.iter().all(Option::is_none) && with.wrap.is_none() {
        return Ok(());
    }
    let paging = options.paging.get_or_insert_default();
    let places = [
        &mut paging.previous,
        &mut paging.next,
        &mut paging.number,
        &mut paging.back,
        &mut paging.stop,
        &mut paging.dial,
    ];
    for (place, new) in places.into_iter().zip(has_new) {
        if let Some(new) = new {
            *place = new.0;
        }
    }
    paging.wraps = with.wrap.unwrap_or(paging.wraps);
    Ok(())
}

fn keys_from(text: &str) -> Result<Vec<u8>, Problem> {
    if text == "all" {
        return Ok(Vec::new());
    }
    let key = |text: &str| {
        let number = text.trim().parse::<u8>().ok();
        let number = number.and_then(|number| number.checked_sub(1));
        number.ok_or_else(|| Problem::Failed(format!("{text} is no key")))
    };
    text.split(',').map(key).collect()
}

fn tell(
    cli: &Cli,
    report: &Report,
    left_out: usize,
    profile: Option<&Profile>,
) -> Result<(), Problem> {
    let mut text = format!("{} sounds", report.sounds);
    if report.new_pages > 0 {
        text += &format!(", {} new pages", report.new_pages);
    }
    if report.left_over > 0 {
        text += &format!(", {} without a free key", report.left_over);
    }
    if left_out > 0 {
        text += &format!(", {left_out} files left out");
    }
    let value = json!({
        "id": report.id, "profile": profile.map(|profile| &profile.id),
        "sounds": report.sounds, "new_pages": report.new_pages,
        "left_over": report.left_over, "left_out": left_out,
    });
    print(cli, &value, &text)
}
