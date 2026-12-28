// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Makes a soundboard out of files or the sounds of a plugin, and changes one. `usrdeck-soundboard`
//! does the work. Here it runs again after every change, so the page shows what there will be, and
//! nothing is in the profile before the button is pressed.

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui::{AnyElement, ClickEvent, Div, PathPromptOptions, div, uniform_list};
use serde_json::{Value, json};
use usrdeck_core::action::FieldKind;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::soundboard::{Colors, Made, Names, Options, Order, Paging, Sound, SoundInfo};
use usrdeck_soundboard::{self as board, Report};

use super::deck::{KEY, OFF, Scale, pitch};
use super::inspector::{ROW, drop_button, tool};
use super::*;
use crate::color_picker::Picked;
use crate::icon::Icon;
use crate::menu::Item as Entry;
use crate::theme::Theme;
use crate::widgets::{
    action_button, button, heading, keyboard, segment, segments, setting, settings_panel, switch,
    tip, wide_setting,
};

const PLAY: &str = "soundboard/play";
/// With less room, the preview goes above the settings.
const TWO: f32 = 980.;
const SIDE: f32 = 380.;
const LINE: f32 = 30.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    NewProfile,
    NewPages,
    Folder(u8),
    FreeKeys,
}

/// What takes a while, such as reading files.
struct Job {
    text: &'static str,
    done: Arc<AtomicUsize>,
    all: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How the profile is afterwards.
struct Plan {
    /// What it was made from.
    base: Arc<Profile>,
    profile: Arc<Profile>,
    report: Report,
    /// The pages with sounds.
    pages: Vec<String>,
}

pub(super) struct Soundboard {
    /// The one that is changed. None: it is new.
    id: Option<String>,
    name: Entity<Input>,
    seen_name: String,
    /// The name is from the folder, and the next folder can give it another one.
    named_by_us: bool,
    /// Only the new ones.
    sounds: Arc<Vec<Sound>>,
    left_out: Vec<(PathBuf, String)>,
    options: Options,
    goes: Goes,
    copies: bool,
    job: Option<Job>,
    planning: Option<Task<()>>,
    plan: Option<Result<Plan, String>>,
    page: usize,
    /// The plugin that was asked for its sounds.
    waits_for: Option<String>,
    renames: Option<(usize, Entity<Input>, Subscription)>,
    focus: FocusHandle,
    /// It has just been opened.
    is_new_here: bool,
    _heard: Subscription,
}

impl Soundboard {
    fn go_to(&mut self, goes: Goes) {
        self.goes = goes;
        // Nobody should get stuck in a folder. The first key leaves it, as in other folders.
        if let (Goes::Folder(_), Some(paging)) = (goes, &mut self.options.paging)
            && paging.back.is_none()
        {
            paging.back = Some(0);
        }
    }
}

/// Everything that a plan depends on.
#[derive(Clone)]
struct Wish {
    base: Arc<Profile>,
    /// The open page, for a folder and for the free keys.
    page: String,
    id: Option<String>,
    name: String,
    deck: DeckInfo,
    options: Options,
    goes: Goes,
    sounds: Arc<Vec<Sound>>,
}

impl Wish {
    fn plan(self) -> Result<Plan, String> {
        let (deck, options) = (&self.deck, self.options);
        let sounds = self.sounds.as_ref().clone();
        let page = self.page;
        let (profile, report) = match (&self.id, self.goes) {
            (Some(id), _) => {
                let (profile, report) = board::change(&self.base, id, deck, options)?;
                if sounds.is_empty() {
                    (profile, report)
                } else {
                    board::add(&profile, id, deck, sounds)?
                }
            }
            (None, Goes::NewProfile) => board::new_profile(&self.name, deck, options, sounds)?,
            (None, goes) => {
                let place = match goes {
                    Goes::Folder(key) => board::Place::Folder {
                        page: page.clone(),
                        key,
                    },
                    Goes::FreeKeys => board::Place::Free { page: page.clone() },
                    _ => board::Place::Pages,
                };
                board::create(&self.base, &self.name, deck, options, sounds, place)?
            }
        };
        let made = profile.soundboards.iter().find(|it| it.id == report.id);
        let made = made.ok_or("the soundboard is not there")?;
        let mut pages: Vec<String> = made.pages.iter().map(|page| page.id.clone()).collect();
        if pages.is_empty() {
            let home = profile
                .pages
                .iter()
                .find(|page| page.items().any(|item| is_sound_of(made, item)));
            pages.push(home.map_or(page, |page| page.id.clone()));
        }
        Ok(Plan {
            base: self.base,
            profile: Arc::new(profile),
            report,
            pages,
        })
    }
}

fn is_sound_of(made: &Made, item: &Item) -> bool {
    made.sounds.iter().any(|sound| sound.item == item.id)
}

/// Only those that nobody has measured yet. Files that cannot be read stay as loud as they are.
fn measure<'a>(
    sounds: impl Iterator<Item = &'a mut Sound>,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize),
) {
    let new = sounds.filter(|sound| sound.board.is_empty() && sound.boost.is_none());
    for (done, sound) in new.enumerate() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        progress(done);
        sound.boost = board::boost(Path::new(&sound.source), stop).ok().flatten();
    }
}

fn count(number: usize, one: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {one}s"),
    }
}

fn words_of(report: &Report) -> String {
    let mut words = count(report.sounds, "sound");
    if report.new_pages > 0 {
        words += &format!(" on {}", count(report.new_pages, "new page"));
    }
    words
}

/// That of the folder.
fn name_of(paths: &[PathBuf]) -> Option<String> {
    let first = paths.first()?;
    let folder = if first.is_dir() {
        first
    } else {
        first.parent()?
    };
    Some(folder.file_name()?.to_string_lossy().into_owned())
}

type KeyOf = fn(&mut Paging) -> &mut Option<u8>;

/// The controls that can be on a key.
const CONTROLS: [(&str, KeyOf); 5] = [
    ("Previous page", |paging| &mut paging.previous),
    ("Next page", |paging| &mut paging.next),
    ("Page number", |paging| &mut paging.number),
    ("Stop all sounds", |paging| &mut paging.stop),
    ("Leave the folder", |paging| &mut paging.back),
];

impl Editor {
    // Opening and closing

    pub(super) fn new_soundboard(
        &mut self,
        goes: Goes,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let options = Options {
            paging: Some(board::usual_paging(&self.deck_for_files())),
            ..Options::default()
        };
        self.open_soundboard(None, "Soundboard", options, goes, cx);
        if !paths.is_empty() {
            self.collect_sounds(paths, cx);
        }
    }

    pub(super) fn change_soundboard(&mut self, id: &str, cx: &mut Context<Self>) {
        let profile = self.document.profile().cloned();
        let made = profile.and_then(|it| it.soundboards.iter().find(|it| it.id == id).cloned());
        if let Some(made) = made {
            self.open_soundboard(Some(made.id), &made.name, made.options, Goes::NewPages, cx);
            self.plan_soundboard(cx);
        }
    }

    fn open_soundboard(
        &mut self,
        id: Option<String>,
        name: &str,
        options: Options,
        goes: Goes,
        cx: &mut Context<Self>,
    ) {
        self.drop_popups();
        self.settings_open = None;
        let name = cx.new(|cx| Input::new(name.to_string(), "Name", cx).tab_stop());
        let heard = cx.observe(&name, |this, name, cx| {
            let text = name.read(cx).text().to_string();
            if let Some(open) = &mut this.soundboard
                && open.seen_name != text
            {
                (open.seen_name, open.named_by_us) = (text, false);
                this.plan_soundboard(cx);
            }
        });
        let seen_name = name.read(cx).text().to_string();
        self.soundboard = Some(Soundboard {
            id,
            name,
            seen_name,
            named_by_us: true,
            sounds: Arc::default(),
            left_out: Vec::new(),
            options,
            goes,
            copies: false,
            job: None,
            planning: None,
            plan: None,
            page: 0,
            waits_for: None,
            renames: None,
            focus: cx.focus_handle(),
            is_new_here: true,
            _heard: heard,
        });
        cx.notify();
    }

    /// The deck is hidden behind the page, and keys that go there would do nothing.
    pub(super) fn focus_soundboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open.is_some() {
            return;
        }
        if let Some(open) = &mut self.soundboard
            && (std::mem::take(&mut open.is_new_here) || self.deck_focus.is_focused(window))
        {
            window.focus(&open.focus, cx);
        }
    }

    /// Escape and the arrow. What takes a while is stopped first.
    pub(super) fn leave_soundboard(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(open) = &mut self.soundboard else {
            return false;
        };
        if open.renames.take().is_none() && open.job.take().is_none() {
            self.soundboard = None;
        }
        cx.notify();
        true
    }

    // Sounds

    /// One file on a key plays there. Several, or a folder, are a soundboard.
    pub(super) fn drop_sounds(
        &mut self,
        spot: &Spot,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> bool {
        let sounds = paths.iter();
        let sounds = sounds.filter(|path| board::is_sound(path) || path.is_dir());
        let sounds: Vec<PathBuf> = sounds.cloned().collect();
        let Some(info) = self.info(PLAY).cloned() else {
            return false;
        };
        let [file] = sounds.as_slice() else {
            if sounds.is_empty() {
                return false;
            }
            self.new_soundboard(Goes::NewPages, sounds, cx);
            return true;
        };
        if file.is_dir() {
            self.new_soundboard(Goes::NewPages, sounds, cx);
            return true;
        }
        let path = file.to_string_lossy().into_owned();
        if self.item(spot).is_some_and(|item| item.action == PLAY) {
            self.select(vec![spot.clone()], cx);
            let change = |item: &mut Item| {
                item.settings["board"] = "".into();
                item.settings["file"] = path.clone().into();
            };
            self.change_item("dropped sound", change, cx);
            return true;
        }
        // With the file from the start, so it is one step to undo.
        let mut info = info;
        for field in &mut info.fields {
            match field.key.as_str() {
                "board" => (field.default, field.ask) = ("".into(), false),
                "file" => field.default = path.clone().into(),
                _ => {}
            }
        }
        self.add(&info, Some(spot.clone()), cx);
        true
    }

    fn pick_sounds(&mut self, folders: bool, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => this.collect_sounds(paths, cx),
                Ok(Err(error)) => {
                    this.tell_problem(format!("Cannot open the file dialog: {error}"), cx);
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Reads the files on another thread, which can take a while with many of them.
    pub(super) fn collect_sounds(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(open) = &self.soundboard else { return };
        if open.job.is_some() {
            return self.tell_problem("Wait until the files before are read.", cx);
        }
        if open.id.is_none()
            && open.named_by_us
            && let Some(name) = name_of(&paths)
        {
            self.name_soundboard(name, cx);
        }
        self.run_job(
            "Reading",
            move |job| {
                let store = super::pictures::store();
                board::collect(&paths, Some(&store), &job.stop, |done, all| {
                    job.at(done, all)
                })
            },
            |this, found, cx| {
                let is_nothing = found.sounds.is_empty() && found.left_out.is_empty();
                if let Some(open) = &mut this.soundboard {
                    open.left_out = found.left_out;
                }
                this.take_sounds(found.sounds, cx);
                if is_nothing {
                    this.tell_problem("There are no sound files in it.", cx);
                }
            },
            cx,
        );
    }

    /// A name that nobody has typed.
    fn name_soundboard(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.soundboard {
            open.seen_name.clone_from(&name);
            open.name.update(cx, |input, cx| input.set_text(name, cx));
        }
    }

    /// Those that are there already are left out.
    pub(super) fn take_sounds(&mut self, new: Vec<Sound>, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.soundboard {
            let sounds = Arc::make_mut(&mut open.sounds);
            let key = |sound: &Sound| (sound.board.clone(), sound.source.clone());
            let mut seen: std::collections::HashSet<_> = sounds.iter().map(key).collect();
            sounds.extend(new.into_iter().filter(|sound| seen.insert(key(sound))));
        }
        self.plan_soundboard(cx);
    }

    fn ask_board(&mut self, board: String, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.soundboard {
            open.waits_for = Some(board.clone());
            self.link.send(Call::Sounds { board });
            cx.notify();
        }
    }

    pub(super) fn hear_sounds(
        &mut self,
        board: String,
        result: Result<Vec<SoundInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &mut self.soundboard else {
            return;
        };
        if open.waits_for.as_ref() != Some(&board) {
            return;
        }
        open.waits_for = None;
        let is_unnamed = open.id.is_none() && open.named_by_us;
        let name = self.boards().into_iter().find(|(id, _)| *id == board);
        let name = name.map_or_else(|| board.clone(), |(_, name)| name);
        match result {
            Ok(sounds) if sounds.is_empty() => {
                self.tell_problem(format!("{name} has no sounds now."), cx);
            }
            Ok(sounds) => {
                if is_unnamed {
                    self.name_soundboard(name, cx);
                }
                let sound = |sound: SoundInfo| Sound {
                    board: board.clone(),
                    source: sound.id,
                    name: sound.name,
                    group: sound.group,
                    picture: sound.picture,
                    seconds: sound.seconds,
                    ..Sound::default()
                };
                self.take_sounds(sounds.into_iter().map(sound).collect(), cx);
            }
            Err(problem) => self.tell_problem(problem, cx),
        }
    }

    /// The plugins with a soundboard that are there now, with their names.
    fn boards(&self) -> Vec<(String, String)> {
        let fields = self.info(PLAY).map_or(&[][..], |info| &info.fields);
        let field = fields.iter().find(|field| field.key == "board");
        let Some(FieldKind::Choice { options, .. }) = field.map(|field| &field.kind) else {
            return Vec::new();
        };
        let there = options.iter().filter(|option| option.note.is_empty());
        let there = there.filter_map(|option| {
            let id = option.value.as_str().filter(|id| !id.is_empty())?;
            Some((id.to_string(), option.label.clone()))
        });
        there.collect()
    }

    // Work on other threads

    fn run_job<T: Send + 'static>(
        &mut self,
        text: &'static str,
        work: impl FnOnce(&Progress) -> T + Send + 'static,
        end: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &mut self.soundboard else {
            return;
        };
        let progress = Progress::default();
        let (done, all, stop) = (
            Arc::clone(&progress.done),
            Arc::clone(&progress.all),
            Arc::clone(&progress.stop),
        );
        let work = cx.background_spawn(async move { work(&progress) });
        let task = cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                // After Escape there is another one, or none.
                if let Some(open) = &mut this.soundboard {
                    open.job = None;
                    end(this, result, cx);
                    cx.notify();
                }
            })
            .ok();
        });
        open.job = Some(Job {
            text,
            done,
            all,
            stop,
            _task: task,
        });
        // The numbers change without anything else that draws.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();
                    this.soundboard.as_ref().is_some_and(|it| it.job.is_some())
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn wish(&self, cx: &gpui::App) -> Option<Wish> {
        let open = self.soundboard.as_ref()?;
        let name = open.name.read(cx).text().trim().to_string();
        Some(Wish {
            base: Arc::clone(self.document.profile()?),
            page: self.open_ids().1,
            id: open.id.clone(),
            name: if name.is_empty() {
                "Soundboard".into()
            } else {
                name
            },
            deck: self.deck_for_files(),
            options: open.options.clone(),
            goes: open.goes,
            sounds: Arc::clone(&open.sounds),
        })
    }

    /// Shows what there will be. A later change takes the place of this one.
    pub(super) fn plan_soundboard(&mut self, cx: &mut Context<Self>) {
        let wish = self.wish(cx);
        let Some(open) = &mut self.soundboard else {
            return;
        };
        cx.notify();
        let wish = wish.filter(|wish| wish.id.is_some() || !wish.sounds.is_empty());
        let Some(wish) = wish else {
            (open.plan, open.planning) = (None, None);
            return;
        };
        let work = cx.background_spawn(async move { wish.plan() });
        open.planning = Some(cx.spawn(async move |this, cx| {
            let plan = work.await;
            this.update(cx, |this, cx| {
                if let Some(open) = &mut this.soundboard {
                    let pages = plan.as_ref().map_or(0, |plan| plan.pages.len());
                    open.page = open.page.min(pages.saturating_sub(1));
                    open.plan = Some(plan);
                    open.planning = None;
                    this.want_preview_icons(cx);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn preview_page(&self) -> Option<&Page> {
        let open = self.soundboard.as_ref()?;
        let plan = open.plan.as_ref()?.as_ref().ok()?;
        plan.profile.page(plan.pages.get(open.page)?)
    }

    fn want_preview_icons(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.preview_page() else {
            return;
        };
        let icons = page.items().filter_map(|item| item.look.icon.clone());
        let icons: Vec<String> = icons.collect();
        self.icons.want(icons.iter().map(String::as_str), cx);
    }

    /// For shots.rs.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn try_soundboard_for_tests(&mut self, cx: &mut Context<Self>) {
        self.change_board(
            |open| {
                open.options.colors = Colors::ByGroup;
                open.options.pages_by_group = true;
                open.go_to(Goes::Folder(0));
                open.left_out = vec![("/sounds/broken.mp3".into(), "it is not complete".into())];
            },
            cx,
        );
    }

    fn change_board(&mut self, change: impl FnOnce(&mut Soundboard), cx: &mut Context<Self>) {
        if let Some(open) = &mut self.soundboard {
            change(open);
        }
        self.plan_soundboard(cx);
    }

    /// Copies and measures first, if that is wanted.
    pub(super) fn finish_soundboard(&mut self, cx: &mut Context<Self>) {
        let (Some(mut wish), Some(open)) = (self.wish(cx), &self.soundboard) else {
            return;
        };
        if open.job.is_some() || (wish.id.is_none() && wish.sounds.is_empty()) {
            return;
        }
        let copies = open.copies;
        let text = match (copies, wish.options.evens_out) {
            (true, _) => "Copying",
            (_, true) => "Listening to",
            _ => "Making",
        };
        self.run_job(
            text,
            move |job| {
                let mut problems = Vec::new();
                let sounds = Arc::make_mut(&mut wish.sounds);
                if copies {
                    let folder = usrdeck_core::paths::data().join("sounds");
                    problems =
                        board::copy(sounds, &folder, &job.stop, |done, all| job.at(done, all));
                }
                if wish.options.evens_out {
                    let id = wish.id.clone();
                    let base = Arc::make_mut(&mut wish.base);
                    let made = base.soundboards.iter_mut();
                    let made = made.filter(|made| Some(&made.id) == id.as_ref());
                    let old = made.flat_map(|made| &mut made.sounds);
                    let old = old.map(|placed| &mut placed.sound);
                    let all: Vec<&mut Sound> = sounds.iter_mut().chain(old).collect();
                    let number = all.len();
                    measure(all.into_iter(), &job.stop, |done| job.at(done, number));
                }
                (wish.clone().plan(), wish, problems)
            },
            |this, (plan, wish, problems), cx| this.put_soundboard(plan, wish, &problems, cx),
            cx,
        );
    }

    fn put_soundboard(
        &mut self,
        plan: Result<Plan, String>,
        mut wish: Wish,
        problems: &[(PathBuf, String)],
        cx: &mut Context<Self>,
    ) {
        let Some(now) = self.document.profile().cloned() else {
            return;
        };
        let is_new = wish.id.is_none() && wish.goes == Goes::NewProfile;
        // Somebody has changed the profile meanwhile, on this window or in another program.
        // What was measured is in the wish.
        let without = |profile: &Profile| Profile {
            soundboards: Vec::new(),
            ..profile.clone()
        };
        let plan = match plan {
            Ok(plan) if !is_new && without(&plan.base) != without(&now) => {
                let measured = std::mem::replace(&mut wish.base, Arc::clone(&now));
                let base = Arc::make_mut(&mut wish.base);
                for made in &mut base.soundboards {
                    let old = measured.soundboards.iter().find(|old| old.id == made.id);
                    for (sound, old) in made.sounds.iter_mut().flat_map(|sound| Some((sound, old?)))
                    {
                        let old = old.sounds.iter().find(|old| old.item == sound.item);
                        sound.sound.boost =
                            old.and_then(|old| old.sound.boost).or(sound.sound.boost);
                    }
                }
                wish.plan()
            }
            plan => plan,
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(problem) => return self.tell_problem(problem, cx),
        };
        let words = words_of(&plan.report);
        let profile = Arc::unwrap_or_clone(plan.profile);
        let first = plan.report.first.clone().or(plan.pages.first().cloned());
        self.soundboard = None;
        if is_new {
            self.document.add_profile(profile);
        } else {
            self.document.change_profile(None, |now| *now = profile);
        }
        self.page_changed(cx);
        if let Some(page) = first {
            self.open_page(&page, cx);
        }
        match problems.first() {
            Some((path, problem)) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                let text = format!(
                    "{words}. {} could not be copied and stay where they are, such as {}: {problem}",
                    count(problems.len(), "file"),
                    name.to_string_lossy()
                );
                self.tell_problem(text, cx);
            }
            None => self.tell(format!("{words}."), false, cx),
        }
    }

    // Drawing

    pub(super) fn soundboard_page(
        &self,
        open: &Soundboard,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wide = f32::from(window.viewport_size().width) >= TWO;
        let narrow = f32::from(window.viewport_size().width) < TWO - 100.;
        let settings = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(16.))
            .children(self.soundboard_settings(open, narrow || !wide, theme, window, cx));
        let preview = self.soundboard_preview(open, theme, cx);
        let list = (!open.sounds.is_empty()).then(|| self.sound_list(open, theme, cx));
        let column = |id: &'static str| {
            div()
                .id(id)
                .min_h_0()
                .overflow_y_scroll()
                .p(px(24.))
                .flex()
                .flex_col()
                .gap(px(16.))
        };
        let body = if wide {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    column("soundboard settings")
                        .flex_1()
                        .min_w_0()
                        .child(settings),
                )
                .child(div().w(px(1.)).flex_none().bg(theme.border))
                .child(
                    div()
                        .w(px(SIDE))
                        .flex_none()
                        .min_h_0()
                        .p(px(24.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(preview)
                        .children(list.map(|list| list.flex_1().min_h_0())),
                )
                .into_any_element()
        } else {
            column("soundboard")
                .flex_1()
                .child(preview)
                .child(settings)
                .children(list.map(|list| list.flex_none().h(px(LINE * 8. + 2.))))
                .into_any_element()
        };
        let page = super::view::panel(theme)
            .track_focus(&open.focus)
            .mx(px(8.))
            .child(self.soundboard_head(open, theme, cx))
            .child(div().h(px(1.)).flex_none().bg(theme.border))
            .child(body);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(page)
            .into_any_element()
    }

    fn soundboard_head(&self, open: &Soundboard, theme: Theme, cx: &mut Context<Self>) -> Div {
        let back = tool("leave soundboard", Icon::ArrowLeft, theme)
            .tooltip(tip("Back"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.leave_soundboard(cx);
            }));
        let is_change = open.id.is_some();
        let title = if is_change {
            open.seen_name.clone()
        } else {
            "New soundboard".into()
        };
        let state = match (&open.job, &open.waits_for) {
            (Some(job), _) => {
                let (done, all) = (
                    job.done.load(Ordering::Relaxed),
                    job.all.load(Ordering::Relaxed),
                );
                match all {
                    0 => format!("{} files", job.text),
                    _ => format!("{} file {} of {all}", job.text, (done + 1).min(all)),
                }
            }
            (None, Some(_)) => "Asking for the sounds".into(),
            (None, None) => String::new(),
        };
        let can = open.job.is_none() && matches!(open.plan, Some(Ok(_)));
        let done = action_button(if is_change { "Save" } else { "Create" }, true, can, theme)
            .when(can, |button| {
                button.on_click(cx.listener(|this, _, _, cx| this.finish_soundboard(cx)))
            });
        div()
            .h(px(60.))
            .px(px(16.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(back)
            .child(
                heading(title)
                    .debug_selector(|| "soundboard head".into())
                    .min_w_0()
                    .truncate(),
            )
            .child(div().flex_1())
            .child(
                div()
                    .debug_selector(|| "soundboard state".into())
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(state),
            )
            .child(done)
    }

    fn soundboard_settings(
        &self,
        open: &Soundboard,
        narrow: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut panels = vec![self.sound_sources(open, narrow, theme, cx)];
        if open.id.is_none() {
            panels.push(self.sound_place(open, narrow, theme, window, cx));
        }
        panels.push(self.sound_look(open, narrow, theme, cx));
        panels.push(self.sound_playing(open, theme, cx));
        let has_pages = open.id.as_ref().map_or(open.goes != Goes::FreeKeys, |id| {
            let made = self.document.profile();
            let made = made.and_then(|it| it.soundboards.iter().find(|it| it.id == *id));
            made.is_some_and(|made| !made.pages.is_empty())
        });
        if has_pages {
            panels.push(self.sound_paging(open, theme, cx));
        }
        panels
    }

    fn sound_sources(
        &self,
        open: &Soundboard,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note = match (open.id.is_some(), open.sounds.len()) {
            (true, 0) => "Those that are added go on the next free places".into(),
            (true, more) => format!("{} more", count(more, "sound")),
            (false, 0) => {
                "OGG Vorbis, MP3, FLAC or WAV. A folder also adds those inside of it".into()
            }
            (false, all) => count(all, "sound"),
        };
        let files = keyboard(button("Add files…", theme), theme)
            .on_click(cx.listener(|this, _, _, cx| this.pick_sounds(false, cx)));
        let folder = keyboard(button("Add folder…", theme), theme)
            .on_click(cx.listener(|this, _, _, cx| this.pick_sounds(true, cx)));
        let boards = self.boards().into_iter().map(|(id, name)| {
            keyboard(button(format!("From {name}"), theme), theme)
                .on_click(cx.listener(move |this, _, _, cx| this.ask_board(id.clone(), cx)))
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(files)
            .child(folder)
            .children(boards);
        let mut rows =
            vec![wide_setting("Sounds", note, buttons, narrow, theme).into_any_element()];
        if let Some((path, problem)) = open.left_out.first() {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let text = match open.left_out.len() {
                1 => format!("{name}: {problem}"),
                more => format!("{name} and {} more: {problem}", more - 1),
            };
            rows.push(
                setting("Cannot be played", text, theme)
                    .debug_selector(|| "left out".into())
                    .into_any_element(),
            );
        }
        let has_files = open.sounds.iter().any(|sound| sound.board.is_empty());
        if has_files {
            let on = open.copies;
            let copies = keyboard(switch("copy sounds", on, theme), theme).on_click(
                cx.listener(move |this, _, _, cx| this.change_board(|open| open.copies = !on, cx)),
            );
            rows.push(
                setting(
                    "Keep copies of the files",
                    "Otherwise the keys stop working when the files are moved",
                    theme,
                )
                .child(copies)
                .into_any_element(),
            );
        }
        settings_panel(rows, theme).into_any_element()
    }

    fn sound_place(
        &self,
        open: &Soundboard,
        narrow: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_focused = open.name.focus_handle(cx).is_focused(window);
        let name = div()
            .debug_selector(|| "soundboard name".into())
            .w(px(260.))
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(if is_focused {
                theme.accent
            } else {
                theme.track
            })
            .child(open.name.clone());
        let free = self.free_keys();
        let folder = match open.goes {
            Goes::Folder(key) => Some(key),
            _ => free.first().copied(),
        };
        let mut options = vec![
            ("New profile", Goes::NewProfile),
            ("New pages", Goes::NewPages),
        ];
        options.extend(folder.map(|key| ("Folder", Goes::Folder(key))));
        options.push(("Free keys", Goes::FreeKeys));
        let page = self.document.page().map(|page| page.name.clone());
        let page = page.unwrap_or_default();
        let note = match open.goes {
            Goes::NewProfile => "A profile with nothing else in it".into(),
            Goes::NewPages => "After the other pages of this profile".into(),
            Goes::Folder(_) => format!("A key on the page “{page}” opens it"),
            Goes::FreeKeys => format!("On the page “{page}”, without pages of its own"),
        };
        let choice = segments("soundboard place", theme).children(options.into_iter().map(
            |(name, goes)| {
                segment(name, goes == open.goes, theme)
                    .debug_selector(|| format!("place {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_board(|open| open.go_to(goes), cx);
                    }))
            },
        ));
        let mut rows = vec![
            wide_setting("Name", "", name, narrow, theme).into_any_element(),
            wide_setting("Where", note, choice, narrow, theme).into_any_element(),
        ];
        if let Goes::Folder(key) = open.goes {
            let keys = free.into_iter().map(|key| (Some(key), key_name(key)));
            let choice = self.board_choice(
                "folder key",
                keys.collect(),
                &Some(key),
                |open, key| {
                    if let Some(key) = key {
                        open.goes = Goes::Folder(key);
                    }
                },
                theme,
                cx,
            );
            rows.push(
                setting("Key that opens it", "", theme)
                    .child(choice)
                    .into_any_element(),
            );
        }
        settings_panel(rows, theme).into_any_element()
    }

    fn free_keys(&self) -> Vec<u8> {
        let keys = 0..self.shape.keys();
        keys.filter(|key| {
            let spot = Spot::Key(*key);
            self.owner_spot(&spot) == spot && self.item(&spot).is_none()
        })
        .collect()
    }

    /// Of the one that is changed, and the new ones.
    fn all_sounds<'a>(&'a self, open: &'a Soundboard) -> impl Iterator<Item = &'a Sound> {
        let made = self.document.profile().zip(open.id.as_ref());
        let made = made.and_then(|(it, id)| it.soundboards.iter().find(|it| it.id == *id));
        let old = made.into_iter().flat_map(|made| &made.sounds);
        old.map(|placed| &placed.sound).chain(open.sounds.iter())
    }

    fn sound_look(
        &self,
        open: &Soundboard,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_groups = self.all_sounds(open).any(|sound| !sound.group.is_empty());
        let has_tags = self.all_sounds(open).any(|sound| sound.tag.is_some());
        let has_covers = self.all_sounds(open).any(|sound| sound.picture.is_some());
        let options = &open.options;
        let mut orders = vec![("Name", Order::Name)];
        orders.extend(has_groups.then_some(("Folder", Order::Folder)));
        orders.extend([("Newest first", Order::Date), ("As added", Order::Added)]);
        let mut rows = vec![board_row(
            "Order",
            "",
            orders,
            &options.order,
            |options, order| options.order = order,
            (narrow, theme),
            cx,
        )];
        if has_tags {
            rows.push(board_row(
                "Names",
                "",
                vec![
                    ("From the files", Names::File),
                    ("From the tags", Names::Tags),
                ],
                &options.names,
                |options, names| options.names = names,
                (narrow, theme),
                cx,
            ));
        }
        let own = match &options.colors {
            Colors::One(color) => color.clone(),
            _ => "#3f6b35".into(),
        };
        let mut colors = vec![("None", Colors::None), ("One", Colors::One(own.clone()))];
        colors.extend(has_groups.then_some(("One per folder", Colors::ByGroup)));
        let is_one = matches!(options.colors, Colors::One(_));
        rows.push(board_row(
            "Color",
            "Behind the names",
            colors,
            &options.colors,
            |options, colors| options.colors = colors,
            (narrow, theme),
            cx,
        ));
        if is_one {
            let color = theme::color(&own).unwrap_or(theme.accent);
            let pick = div()
                .id("soundboard color")
                .debug_selector(|| "soundboard color".into())
                .size(px(ROW))
                .flex_none()
                .rounded(px(8.))
                .border_1()
                .border_color(theme.track)
                .bg(color)
                .cursor_pointer()
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.pick_board_color(color, event.position(), window, cx);
                }));
            rows.push(
                setting("Which color", own, theme)
                    .child(keyboard(pick, theme))
                    .into_any_element(),
            );
        }
        if has_groups {
            rows.push(board_switch(
                "New page for each folder",
                "",
                options.pages_by_group,
                |options, on| options.pages_by_group = on,
                theme,
                cx,
            ));
        }
        if has_covers {
            rows.push(board_switch(
                "Covers from the files",
                "",
                options.covers,
                |options, on| options.covers = on,
                theme,
                cx,
            ));
        }
        rows.push(board_switch(
            "Names on the keys",
            "",
            !options.hide_title,
            |options, on| options.hide_title = !on,
            theme,
            cx,
        ));
        settings_panel(rows, theme).into_any_element()
    }

    fn pick_board_color(
        &mut self,
        current: gpui::Rgba,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popups(window, cx);
        let none = "None".into();
        let picker = cx.new(|cx| ColorPicker::new(Some(current), none, at, window, cx));
        self.popup = vec![cx.subscribe_in(
            &picker,
            window,
            |this, _, event: &Picked, window, cx| match event {
                Picked::Color(color) => {
                    let colors = color.clone().map_or(Colors::None, Colors::One);
                    this.change_board(|open| open.options.colors = colors, cx);
                }
                Picked::Done => {
                    this.close_popups(window, cx);
                }
            },
        )];
        self.color_picker = Some(picker);
        cx.notify();
    }

    fn sound_playing(&self, open: &Soundboard, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let set = |open: &mut Soundboard, key: &str, value: Value| {
            open.options.settings.insert(key.into(), value);
        };
        let mut rows = Vec::new();
        let fields = self.info(PLAY).map_or(&[][..], |info| &info.fields);
        let press = fields.iter().find(|field| field.key == "press");
        if let Some((field, FieldKind::Choice { options, .. })) =
            press.map(|field| (field, &field.kind))
        {
            let now = open.options.settings.get("press").unwrap_or(&field.default);
            let options = options.iter();
            let options = options.map(|option| (option.value.clone(), option.label.clone()));
            let choice = self.board_choice(
                "press of sounds",
                options.collect(),
                now,
                move |open, value| set(open, "press", value),
                theme,
                cx,
            );
            rows.push(
                setting(field.label.clone(), "", theme)
                    .child(choice)
                    .into_any_element(),
            );
        }
        let now = open.options.settings.get("volume").and_then(Value::as_u64);
        let volumes = (1..=10).rev().map(|step| step * 10);
        let volumes = volumes.map(|volume: u64| (volume, format!("{volume} %")));
        let choice = self.board_choice(
            "volume of sounds",
            volumes.collect(),
            &now.unwrap_or(100),
            move |open, value| set(open, "volume", json!(value)),
            theme,
            cx,
        );
        rows.push(
            setting("Volume", "", theme)
                .child(choice)
                .into_any_element(),
        );
        rows.push(board_switch(
            "Equally loud",
            "usrdeck then reads every file from start to end, which can take a while",
            open.options.evens_out,
            |options, on| options.evens_out = on,
            theme,
            cx,
        ));
        settings_panel(rows, theme).into_any_element()
    }

    fn sound_paging(&self, open: &Soundboard, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let deck = self.deck_for_files();
        let paging = open.options.paging.clone();
        let has = paging.is_some();
        let toggle = keyboard(switch("controls for pages", has, theme), theme).on_click(
            cx.listener(move |this, _, _, cx| {
                let paging = (!has).then(|| board::usual_paging(&this.deck_for_files()));
                this.change_board(|open| open.options.paging = paging, cx);
            }),
        );
        let mut rows = vec![
            setting(
                "Controls on every page",
                "Without them, a swipe or keys of your own turn the pages",
                theme,
            )
            .child(toggle)
            .into_any_element(),
        ];
        let Some(mut paging) = paging else {
            return settings_panel(rows, theme).into_any_element();
        };
        let in_folder = match open.id {
            Some(_) => paging.back.is_some(),
            None => matches!(open.goes, Goes::Folder(_)),
        };
        for (name, place) in CONTROLS {
            if name == "Leave the folder" && !in_folder {
                continue;
            }
            let keys = (0..deck.keys()).map(|key| (Some(key), key_name(key)));
            let keys = std::iter::once((None, "None".to_string())).chain(keys);
            let now = *place(&mut paging);
            let choice = self.board_choice(
                name,
                keys.collect(),
                &now,
                move |open, key| {
                    if let Some(paging) = &mut open.options.paging {
                        // Two controls cannot be on one key.
                        for (_, other) in CONTROLS {
                            if key.is_some() && *other(paging) == key {
                                *other(paging) = None;
                            }
                        }
                        *place(paging) = key;
                    }
                },
                theme,
                cx,
            );
            rows.push(setting(name, "", theme).child(choice).into_any_element());
        }
        if deck.dials > 0 {
            let dials = (0..deck.dials).map(|dial| (Some(dial), format!("Dial {}", dial + 1)));
            let dials = std::iter::once((None, "None".to_string())).chain(dials);
            let choice = self.board_choice(
                "dial for pages",
                dials.collect(),
                &paging.dial,
                |open, dial| {
                    if let Some(paging) = &mut open.options.paging {
                        paging.dial = dial;
                    }
                },
                theme,
                cx,
            );
            let note = "The touch strip shows the page above it";
            rows.push(
                setting("Turn pages with", note, theme)
                    .child(choice)
                    .into_any_element(),
            );
        }
        rows.push(board_switch(
            "Start over after the last page",
            "",
            paging.wraps,
            |options, on| {
                if let Some(paging) = &mut options.paging {
                    paging.wraps = on;
                }
            },
            theme,
            cx,
        ));
        settings_panel(rows, theme).into_any_element()
    }

    fn board_choice<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: Vec<(T, String)>,
        now: &T,
        set: impl Fn(&mut Soundboard, T) + Clone + 'static,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = options.iter().find(|(value, _)| value == now);
        let name = name.map_or_else(String::new, |(_, name)| name.clone());
        let now = now.clone();
        drop_button(id, name, None, theme)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let entity = cx.entity();
                let entries = options.iter().cloned().map(|(value, name)| {
                    let (entity, set, is_now) = (entity.clone(), set.clone(), value == now);
                    Entry::action(name, move |_, cx| {
                        entity.update(cx, |this, cx| {
                            this.change_board(|open| set(open, value.clone()), cx);
                        });
                    })
                    .checked(is_now)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            }))
            .into_any_element()
    }

    /// The keys of one page, as they will be.
    fn soundboard_preview(&self, open: &Soundboard, theme: Theme, cx: &mut Context<Self>) -> Div {
        let shape = self.shape;
        let columns = f32::from(shape.columns.max(1));
        let gap = 8.;
        let size = ((SIDE - 48. - gap * (columns - 1.)) / columns)
            .floor()
            .min(96.);
        let scale = Scale::of_keys(shape, size);
        let height = KEY * pitch(shape);
        let page = self.preview_page();
        let columns = usize::from(shape.columns);
        let keys: Vec<u8> = (0..shape.columns.saturating_mul(shape.rows)).collect();
        let rows = keys.chunks(columns.max(1)).map(|row| {
            let tiles = row.iter().map(|key| {
                let item = page.and_then(|page| page.keys.get(key));
                div()
                    .debug_selector(|| match item {
                        Some(_) => format!("preview {key}"),
                        None => format!("preview empty {key}"),
                    })
                    .size(px(size))
                    .flex_none()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.track)
                    .bg(gpui::rgb(OFF))
                    .children(item.map(|item| self.face(item, scale, height)))
            });
            div().flex().gap(px(gap)).children(tiles)
        });
        let grid = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(gap))
            .children(rows);
        let (pages, words, problem) = match &open.plan {
            Some(Ok(plan)) => (plan.pages.len(), words_of(&plan.report), None),
            Some(Err(problem)) => (0, String::new(), Some(problem.clone())),
            None => (0, String::new(), None),
        };
        let left_over = match &open.plan {
            Some(Ok(plan)) if plan.report.left_over > 0 => Some(format!(
                "{} without a free key",
                count(plan.report.left_over, "sound")
            )),
            _ => None,
        };
        let at = open.page;
        let step = |id: &'static str, icon: Icon, to: Option<usize>, cx: &mut Context<Self>| {
            let button = tool(id, icon, theme);
            match to {
                Some(to) => button.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(open) = &mut this.soundboard {
                        open.page = to;
                    }
                    this.want_preview_icons(cx);
                    cx.notify();
                })),
                None => button.opacity(0.4).cursor_default(),
            }
        };
        let turn = (pages > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(step("page before", Icon::CaretLeft, at.checked_sub(1), cx))
                .child(format!("{} of {pages}", at + 1))
                .child(step(
                    "page after",
                    Icon::CaretRight,
                    (at + 1 < pages).then_some(at + 1),
                    cx,
                ))
        });
        let foot = div()
            .h(px(ROW))
            .flex()
            .items_center()
            .child(
                div()
                    .debug_selector(|| "soundboard words".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(words),
            )
            .children(turn);
        let problem = problem.or(left_over).map(|text| {
            div()
                .debug_selector(|| "soundboard problem".into())
                .flex()
                .gap(px(8.))
                .child(Icon::Warning.draw(15., theme.danger))
                .child(div().flex_1().min_w_0().child(text))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(grid)
            .child(foot)
            .children(problem)
    }

    /// Only the lines that can be seen are made, since there can be thousands.
    fn sound_list(&self, open: &Soundboard, theme: Theme, cx: &mut Context<Self>) -> Div {
        div()
            .debug_selector(|| "sound list".into())
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .child(
                uniform_list(
                    "sounds",
                    open.sounds.len(),
                    cx.processor(move |this, range, window, cx| {
                        this.sound_lines(range, Theme::of(window), cx)
                    }),
                )
                .size_full(),
            )
    }

    fn sound_lines(
        &mut self,
        range: Range<usize>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(open) = &self.soundboard else {
            return Vec::new();
        };
        let sounds = open.sounds.get(range.clone()).unwrap_or_default();
        let lines = range.zip(sounds).map(|(ix, sound)| {
            let renamed = open.renames.as_ref().filter(|(at, ..)| *at == ix);
            let name = match renamed {
                Some((_, input, _)) => div().flex_1().child(input.clone()).into_any_element(),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(board::title(sound, &open.options).to_string())
                    .into_any_element(),
            };
            let group = (!sound.group.is_empty() && renamed.is_none()).then(|| {
                div()
                    .max_w(px(110.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(sound.group.clone())
            });
            let rename = keyboard(
                small(format!("rename sound {ix}"), Icon::PencilSimple, theme),
                theme,
            )
            .tooltip(tip("Rename"))
            .on_click(cx.listener(move |this, _, window, cx| this.rename_sound(ix, window, cx)));
            let remove = keyboard(small(format!("remove sound {ix}"), Icon::X, theme), theme)
                .tooltip(tip("Leave out"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_board(
                        |open| {
                            open.renames = None;
                            Arc::make_mut(&mut open.sounds).remove(ix);
                        },
                        cx,
                    );
                }));
            div()
                .debug_selector(|| format!("sound {ix}"))
                .h(px(LINE))
                .w_full()
                .pl(px(12.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(name)
                .children(group)
                .child(rename)
                .child(remove)
                .into_any_element()
        });
        lines.collect()
    }

    fn rename_sound(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.soundboard else {
            return;
        };
        let Some(sound) = open.sounds.get(ix) else {
            return;
        };
        let name = board::title(sound, &open.options).to_string();
        let input = cx.new(|cx| {
            let mut input = Input::new(name, "Name", cx);
            input.select_all_text(cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        let heard = cx.subscribe(&input, move |this, input, event, cx| {
            let keep = match event {
                InputEvent::Submit | InputEvent::Leave => true,
                InputEvent::Cancel => false,
                _ => return,
            };
            let name = input.read(cx).text().trim().to_string();
            this.change_board(
                |open| {
                    if open.renames.take().is_some()
                        && keep
                        && !name.is_empty()
                        && let Some(sound) = Arc::make_mut(&mut open.sounds).get_mut(ix)
                        && board::title(sound, &open.options) != name
                    {
                        // The name of the user counts also when those of the tags are wanted.
                        sound.name = name;
                        sound.tag = None;
                    }
                },
                cx,
            );
        });
        open.renames = Some((ix, input, heard));
        cx.notify();
    }
}

fn key_name(key: u8) -> String {
    format!("Key {}", u16::from(key) + 1)
}

fn small(id: String, icon: Icon, theme: Theme) -> gpui::Stateful<Div> {
    div()
        .debug_selector(|| id.clone())
        .id(SharedString::from(id))
        .size(px(24.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|button| button.bg(theme.hover))
        .child(icon.draw(12., theme.muted))
}

fn board_row<T: Clone + PartialEq + 'static>(
    title: &'static str,
    note: &'static str,
    options: Vec<(&'static str, T)>,
    now: &T,
    set: fn(&mut Options, T),
    (narrow, theme): (bool, Theme),
    cx: &mut Context<Editor>,
) -> AnyElement {
    let choice = segments(title, theme).children(options.into_iter().map(|(name, value)| {
        segment(name, value == *now, theme)
            .debug_selector(|| format!("{title} {name}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                let value = value.clone();
                this.change_board(|open| set(&mut open.options, value), cx);
            }))
    }));
    wide_setting(title, note, choice, narrow, theme).into_any_element()
}

fn board_switch(
    title: &'static str,
    note: &'static str,
    on: bool,
    set: fn(&mut Options, bool),
    theme: Theme,
    cx: &mut Context<Editor>,
) -> AnyElement {
    let toggle =
        keyboard(switch(title, on, theme), theme).on_click(cx.listener(move |this, _, _, cx| {
            this.change_board(|open| set(&mut open.options, !on), cx)
        }));
    setting(title, note, theme).child(toggle).into_any_element()
}

/// Between the thread that works and the window.
#[derive(Default)]
struct Progress {
    done: Arc<AtomicUsize>,
    all: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Progress {
    fn at(&self, done: usize, all: usize) {
        self.done.store(done, Ordering::Relaxed);
        self.all.store(all, Ordering::Relaxed);
    }
}
