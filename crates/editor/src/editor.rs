// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The window: which profile, page and item are open, and what happens to them.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, ClipboardItem, Context, DismissEvent, Entity, FocusHandle, Focusable, MouseMoveEvent,
    Pixels, Point, RenderImage, ScrollHandle, SharedString, Size, Subscription, Task, Window,
    prelude::*, px,
};
use image::{Frame, RgbaImage};
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::deck::{DeckDetails, DeckStatus};
use usrdeck_core::grant::CodeState;
use usrdeck_core::ipc::{
    Call, Input as Press, Part, PluginInfo, Settings as DaemonSettings, Status,
};
use usrdeck_core::model::{Item, Look, Page, Profile};
use usrdeck_core::provider::Command;
use usrdeck_core::stats::Statistics;

use crate::color_picker::ColorPicker;
use crate::document::{Change, Document};
use crate::finder::Finder;
use crate::icon_picker::IconPicker;
use crate::input::{Input, InputEvent};
use crate::keymap::{self, first_key, with_key};
use crate::keymap_page::{self, KeymapPage};
use crate::keys::*;
use crate::link::{Link, News};
use crate::menu::{self, Menu};
use crate::pack::Icons;
use crate::programs::Program;
use crate::quick::Quick;
use crate::settings::{self, Settings};
use crate::spot::{self, Copied, Shape, Spot};
use crate::strip::{self, Edge, Strip};
use crate::theme;

mod actions_list;
mod ask;
mod blocks;
mod browser;
mod closed;
mod code;
mod code_window;
mod deck;
mod deck_details;
mod drag;
mod effects;
mod gestures;
mod grants;
mod hearing;
mod hold_menu;
mod inspector;
mod install;
mod links;
mod look_up;
mod menus;
mod notices;
mod pictures;
mod plugins;
mod programs;
mod routines;
mod settings_page;
mod share;
mod slideshow;
mod snow;
mod soundboard;
mod span;
mod standby;
mod statistics;
mod toggles;
mod turns;
mod unused;
mod view;
mod which;

pub use code_window::CodeWindow;
pub(crate) use inspector::{value_text, web_link};

use drag::Hint;
use inspector::Fields;
use settings_page::Category;

/// Changes are saved after this long without another one.
const SAVE_AFTER: Duration = Duration::from_millis(350);
/// The daemon may still report the page from before for this long.
const PAGE_SETTLES: Duration = Duration::from_secs(1);
const NOTICE_SHOWN: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Connection {
    Waiting,
    Offline(String),
    Online,
}

struct Notice {
    text: SharedString,
    is_problem: bool,
    /// A file that was written, for a button that shows it in its folder.
    file: Option<PathBuf>,
    /// Something was installed that can go on the deck.
    adds: Option<install::Adds>,
}

/// What the deck shows for an item.
struct Picture {
    image: Arc<RenderImage>,
    /// To see whether a new one differs.
    pixels: RgbaImage,
}

/// A widget whose edge is held.
struct Resize {
    id: String,
    edge: Edge,
    place: (u32, u32),
}

enum Renaming {
    Page(String),
    Profile,
}

/// A name that is being edited in its place. It hears its own field, so nothing else that opens
/// can cut that off.
struct Rename {
    what: Renaming,
    input: Entity<Input>,
    is_left: bool,
    _heard: Subscription,
}

pub struct Editor {
    document: Document,
    link: Link,
    connection: Connection,
    status: Option<Status>,
    actions: Rc<Vec<ActionInfo>>,
    plugins: Vec<PluginInfo>,
    /// Items and plugins with code, and what the user allowed.
    code: Vec<CodeState>,
    own_code: code::Code,
    /// What is ticked for this code before the user says yes.
    grant_choice: Option<grants::Choice>,
    /// The settings of plugins, in the form of items, so they are drawn and changed like those.
    plugin_items: Vec<(Item, ActionInfo)>,
    /// Changed settings that the daemon does not have yet, by the id of the plugin.
    option_changes: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    sending_options: Option<Task<()>>,
    /// The plugin that the user is asked about.
    removes_plugin: Option<String>,
    /// What there is to install, and the question before it.
    shelf: browser::Shelf,
    install: Option<install::Install>,
    /// Pictures that nothing uses.
    unused: unused::Unused,
    /// The settings of the daemon. None: not known.
    daemon: Option<DaemonSettings>,
    /// The families that are installed.
    /// The apps that sent a notification since the daemon started.
    notice_apps: Vec<String>,
    /// By `Settings::snow`. None: not known.
    winter: Option<usrdeck_core::sky::Winter>,
    fonts: Vec<String>,
    programs: programs::Programs,
    /// Of commands that do not say it. None: asked for, or unknown.
    program_names: HashMap<String, Option<String>>,
    /// The one that was chosen last. Its name makes room for the next one.
    last_program: Option<Program>,
    decks: Vec<DeckStatus>,
    details: Option<Box<DeckDetails>>,
    /// The item whose panel lies over the whole strip of the deck.
    panel: Option<String>,
    /// The field whose sound is playing, to hear what it is like.
    trying: Option<inspector::SettingKey>,
    /// How many tried sounds have no reply yet. Only the last of them can still be playing.
    sounds: usize,
    /// The open list of sounds, which plays the marked one.
    hearing: Option<hearing::Hearing>,
    statistics: Option<Box<Statistics>>,
    /// None: this year.
    statistics_year: Option<i16>,
    /// The question before everything is deleted.
    deletes_statistics: bool,
    /// Asks again as long as a page with numbers is open.
    asks: Option<Task<()>>,
    /// The window as the next crash report tells it.
    told_window: Option<(Size<Pixels>, bool)>,
    shape: Shape,
    /// The profile and page that the deck shows. Pictures belong to them.
    on_deck: Option<(String, String)>,
    /// When another page was asked for.
    asked: Option<Instant>,
    /// Sent, but not confirmed yet.
    sent: HashMap<String, Arc<Profile>>,
    saving: Option<Task<()>>,

    /// The last one is where the keyboard is.
    selected: Vec<Spot>,
    pictures: HashMap<String, Picture>,
    strip_picture: Option<RgbaImage>,
    icons: Icons,

    hint: Option<Hint>,
    /// How far from its left edge a dragged thing is held, in pixels.
    grab: f32,
    resizing: Option<Resize>,
    strip_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// An item over several keys whose edge is held.
    spanning: Option<span::Held>,
    keys_bounds: Rc<Cell<Bounds<Pixels>>>,

    fields: Fields,
    /// The extra whose settings are shown.
    open_extra: Option<String>,
    /// The settings of a slideshow are open above those of the item.
    show_open: bool,
    /// A file with single items that goes out or comes in.
    sharing: Option<share::Sharing>,
    /// How a block changes is shown.
    block_open: bool,
    /// What blocks can ask for.
    conditions: Vec<usrdeck_core::block::ConditionInfo>,
    /// The same, so that their settings are drawn like those of actions.
    condition_infos: Vec<ActionInfo>,
    /// The tests of the open branch, as items.
    test_items: Vec<Item>,
    block_states: HashMap<String, usrdeck_core::block::BlockState>,
    routines: routines::Routines,
    /// The page that makes or changes one.
    soundboard: Option<soundboard::Soundboard>,
    /// The block whose branch the deck shows because it is open here.
    held: Option<String>,
    /// Plays the preview of a change again.
    replay: usize,
    /// Of a widget, to give it to others.
    copied_width: Option<u32>,
    advanced_open: bool,
    inspector_scroll: ScrollHandle,
    search: Entity<Input>,
    query: String,
    /// The action that the arrow keys chose in the list.
    list_cursor: usize,
    list_scroll: ScrollHandle,
    closed_categories: Vec<String>,

    settings: Settings,
    settings_file: PathBuf,
    settings_open: Option<Category>,
    /// The plugins that run because their settings are open.
    looks_at: Vec<String>,
    shortcuts: Entity<KeymapPage>,
    accent: Entity<Input>,
    accent_seen: String,
    numbers: standby::Numbers,
    closed_preview: closed::Preview,
    samples: effects::Samples,
    autostart: Option<bool>,
    brightness: Option<u8>,
    brightness_bounds: Rc<Cell<Bounds<Pixels>>>,
    brightness_held: bool,

    menu: Option<Entity<Menu>>,
    icon_picker: Option<Entity<IconPicker>>,
    color_picker: Option<Entity<ColorPicker>>,
    quick: Option<Entity<Quick>>,
    /// The open box of a setting that a plugin searches for.
    finder: Option<Entity<Finder>>,
    look_ups: look_up::LookUps,
    /// What was chosen last for a setting that is asked for, see `Field::ask`.
    answers: HashMap<String, serde_json::Value>,
    renaming: Option<Rename>,
    popup: Vec<Subscription>,
    notice: Option<Notice>,
    notice_ends: Option<Task<()>>,
    /// The mouse went down on the title bar.
    moving: bool,
    mouse_held: bool,
    /// Something was open when the mouse went down, and this click only closes it.
    closes_popup: bool,

    focus: FocusHandle,
    deck_focus: FocusHandle,
    _listen: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Editor {
    pub fn new(
        (link, news): (Link, async_channel::Receiver<News>),
        settings_file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (settings, problem) = match settings::load(&settings_file) {
            Ok(settings) => (settings, None),
            Err(error) => (
                Settings::default(),
                Some(format!("Cannot read {}: {error}", settings_file.display())),
            ),
        };
        theme::choose(&settings);
        keymap::apply(&settings.keys, cx);
        let shortcuts = cx.new(|cx| KeymapPage::new(settings.keys.clone(), window, cx));
        // Not with the window. GPUI takes the last one that drew something of the editor, which can
        // be the window for code. Once that is closed, this would end and never hear the deck again.
        let listen = cx.spawn(async move |this, cx| {
            // The deck can have many more pictures in a second, and each one means that the whole
            // window is drawn again.
            let mut next = Instant::now();
            while let Ok(item) = news.recv().await {
                if let News::Pictures(pictures) = item {
                    let pause = next.saturating_duration_since(Instant::now());
                    if !pause.is_zero() {
                        cx.background_executor().timer(pause).await;
                    }
                    next = Instant::now() + PICTURES;
                    let work = async move { pictures.take() };
                    let pictures = cx.background_executor().spawn(work).await;
                    let hear = |this: &mut Self, cx: &mut Context<Self>| {
                        this.hear_pictures(pictures, cx);
                    };
                    if this.update(cx, hear).is_err() {
                        return;
                    }
                    continue;
                }
                if this.update(cx, |this, cx| this.hear(item, cx)).is_err() {
                    return;
                }
            }
            // Its thread is gone. Without this the window would look as if all was well.
            let text = "The connection to usrdeckd has ended. Start usrdeck again.";
            this.update(cx, |this, cx| this.hear(News::Offline(text.into()), cx))
                .ok();
        });
        let search = cx.new(|cx| Input::new("", "Search actions", cx).tab_stop());
        let accent_text = settings.accent.clone().unwrap_or_default();
        let accent = cx.new(|cx| Input::new(accent_text.clone(), "#rrggbb", cx).tab_stop());
        let this = cx.weak_entity();
        let subscriptions = vec![
            cx.observe(&search, |this, _, cx| this.search_typed(cx)),
            cx.subscribe_in(&search, window, Self::search_event),
            cx.observe(&accent, |this, _, cx| this.accent_typed(cx)),
            cx.subscribe(&shortcuts, |this, _, event: &keymap_page::Changed, cx| {
                this.change_settings(|settings| settings.keys.clone_from(&event.0), cx);
                keymap::apply(&event.0, cx);
            }),
            // What had the focus is not drawn anymore. Without this, no shortcut would work.
            cx.on_focus_lost(window, |this, window, cx| {
                let to = match this.settings_open {
                    Some(_) => &this.focus,
                    None => &this.deck_focus,
                };
                window.focus(to, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.mouse_held = false;
                    this.end_rename(true, window, cx);
                }
            }),
            cx.intercept_keystrokes(move |event, _, cx| {
                this.update(cx, |this, cx| this.record_shortcut(event, cx))
                    .ok();
            }),
        ];
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            CodeWindow::finish_all(&this, cx);
            this.update(cx, |this, cx| this.save_now(cx)).ok();
            true
        });
        let deck_focus = cx.focus_handle().tab_index(0).tab_stop(true);
        window.focus(&deck_focus, cx);
        let mut this = Self {
            document: Document::default(),
            link,
            connection: Connection::Waiting,
            status: None,
            actions: Rc::default(),
            plugins: Vec::new(),
            code: Vec::new(),
            own_code: code::Code::default(),
            grant_choice: None,
            plugin_items: Vec::new(),
            option_changes: BTreeMap::new(),
            sending_options: None,
            removes_plugin: None,
            shelf: browser::Shelf::new(cx),
            install: None,
            unused: unused::Unused::default(),
            daemon: None,
            fonts: Vec::new(),
            notice_apps: Vec::new(),
            winter: None,
            programs: Default::default(),
            program_names: HashMap::new(),
            last_program: None,
            decks: Vec::new(),
            details: None,
            panel: None,
            trying: None,
            sounds: 0,
            hearing: None,
            statistics: None,
            statistics_year: None,
            deletes_statistics: false,
            asks: None,
            told_window: None,
            shape: Shape::default(),
            on_deck: None,
            asked: None,
            sent: HashMap::new(),
            saving: None,
            selected: vec![Spot::Key(0)],
            pictures: HashMap::new(),
            strip_picture: None,
            icons: Icons::default(),
            hint: None,
            grab: 0.,
            resizing: None,
            strip_bounds: Rc::default(),
            spanning: None,
            keys_bounds: Rc::default(),
            fields: Fields::default(),
            open_extra: None,
            show_open: false,
            sharing: None,
            block_open: false,
            conditions: Vec::new(),
            condition_infos: Vec::new(),
            test_items: Vec::new(),
            block_states: HashMap::new(),
            routines: routines::Routines::default(),
            held: None,
            replay: 0,
            copied_width: None,
            advanced_open: false,
            inspector_scroll: ScrollHandle::new(),
            search,
            query: String::new(),
            list_cursor: 0,
            list_scroll: ScrollHandle::new(),
            closed_categories: Vec::new(),
            settings,
            settings_file,
            settings_open: None,
            looks_at: Vec::new(),
            shortcuts,
            accent,
            accent_seen: accent_text,
            numbers: standby::Numbers::new(cx),
            closed_preview: Default::default(),
            samples: effects::Samples::default(),
            autostart: None,
            brightness: None,
            brightness_bounds: Rc::default(),
            brightness_held: false,
            menu: None,
            icon_picker: None,
            color_picker: None,
            quick: None,
            finder: None,
            look_ups: look_up::LookUps::default(),
            answers: HashMap::new(),
            soundboard: None,
            renaming: None,
            popup: Vec::new(),
            notice: None,
            notice_ends: None,
            moving: false,
            mouse_held: false,
            closes_popup: false,
            focus: cx.focus_handle(),
            deck_focus,
            _listen: listen,
            _subscriptions: subscriptions,
        };
        // The settings can close in many ways.
        cx.observe_self(|this, cx| {
            this.look_at_plugins();
            this.show_numbers(cx);
        })
        .detach();
        if let Some(problem) = problem {
            this.tell_problem(problem, cx);
        }
        this
    }

    // The daemon

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Connected => {
                self.connection = Connection::Online;
                self.sent.clear();
                (self.trying, self.sounds) = (None, 0);
                self.on_deck = None;
                self.panel = None;
                self.held = None;
                self.looks_at.clear();
                self.block_states.clear();
                self.shelf.disconnected();
                self.lose_install("The connection to usrdeckd was lost.", cx);
                self.routines.disconnected();
                self.document.forget_sent_routines();
                self.look_ups_connected(cx);
                self.ask_names();
            }
            News::Found(number, result) => self.hear_found(number, result, cx),
            News::Offline(reason) => {
                self.block_states.clear();
                self.shelf.disconnected();
                self.lose_install("The connection to usrdeckd was lost.", cx);
                self.routines.disconnected();
                self.connection = Connection::Offline(reason);
                self.hearing = None;
                self.status = None;
                (self.trying, self.sounds) = (None, 0);
                self.look_ups_connected(cx);
            }
            News::Status(status) => self.hear_status(status, cx),
            News::Profiles(profiles) => {
                let is_empty = profiles.is_empty();
                self.document.load(profiles);
                if is_empty && self.document.profiles().is_empty() {
                    let first = crate::document::new_profile("Default".into());
                    self.document.add_profile(first);
                }
                if let Some((profile, page)) = self.on_deck.clone() {
                    self.document.open(&profile, Some(&page));
                }
                self.changed(cx);
            }
            News::Actions(mut actions) => {
                actions.extend([only_a_look(), toggles::toggle_action()]);
                self.icons
                    .want(actions.iter().map(|action| &*action.icon), cx);
                self.actions = Rc::new(actions);
                self.want_search_icons(cx);
                self.refresh_fields(cx);
            }
            News::Plugins(plugins) => self.hear_plugins(plugins, cx),
            News::Code(code) => self.hear_code(code),
            News::Console(line) => return self.hear_line(line, cx),
            News::Settings(settings) => self.hear_settings(settings, cx),
            News::Fonts(fonts) => self.fonts = fonts,
            News::NoticeApps(apps) => self.notice_apps = apps,
            News::Winter(winter) => self.winter = Some(winter),
            News::Sounds(board, sounds) => self.hear_sounds(board, sounds, cx),
            News::Decks(decks) => self.decks = decks,
            News::Details(details) => self.details = details,
            News::Statistics(all) => self.statistics = Some(all),
            News::Panel(item) => {
                self.panel = item;
                self.cut_strip(cx);
            }
            News::Conditions(all) => self.hear_conditions(all, cx),
            News::Routines(all) => self.hear_routines(all, cx),
            News::RoutineStates(states) => self.routines.hear(states),
            News::Browser(browser) => self.hear_browser(browser, cx),
            News::Catalog(result) => self.hear_catalog(result, cx),
            News::Preview(id, picture) => self.hear_preview(&id, picture, cx),
            News::Updates(updates) => self.shelf.updates = updates,
            News::Question(number, result) => self.hear_question(number, result, cx),
            News::Installing(progress) => self.hear_progress(progress),
            News::Installed(number, result) => self.hear_installed(number, result, cx),
            News::Topics(topics) => self.routines.topics = topics,
            News::Block(state) => self.hear_block(state, cx),
            News::Slide { show, index } => self.hear_slide(&show, index as usize, cx),
            News::Profile(profile) => {
                self.sent.remove(&profile.id);
                self.document.daemon_has(*profile);
                self.cut_strip(cx);
                self.changed(cx);
            }
            News::ProfileDeleted(id) => {
                self.sent.remove(&id);
                self.document.daemon_deleted(&id);
                self.changed(cx);
            }
            News::Pictures(pictures) => return self.hear_pictures(pictures.take(), cx),
            News::Input(press) => self.pressed_on_deck(press, cx),
            News::ActionFailed { item, message } => {
                let name = self.document.page().and_then(|page| {
                    let item = page.find(&item)?;
                    Some(self.name_of(item))
                });
                let text = match name {
                    Some(name) => format!("{name}: {message}"),
                    None => message,
                };
                self.tell_problem(text, cx);
            }
            News::SoundOver(problem) => {
                self.sounds = self.sounds.saturating_sub(1);
                if self.sounds == 0 {
                    self.trying = None;
                }
                if let Some(message) = problem {
                    self.tell_problem(message, cx);
                }
            }
            News::Refused(message) => {
                self.sent.clear();
                self.document.forget_sent_routines();
                self.tell_problem(message, cx);
            }
        }
        cx.notify();
    }

    fn hear_pictures(&mut self, pictures: Vec<(Part, RgbaImage)>, cx: &mut Context<Self>) {
        let mut is_new = false;
        for (part, picture) in pictures {
            is_new |= match part {
                Part::Strip => {
                    self.strip_picture = Some(picture);
                    self.cut_strip(cx)
                }
                Part::Key(key) => {
                    let Some(page) = self.page_on_deck() else {
                        continue;
                    };
                    let id = match page.keys.get(&key) {
                        Some(item) => item.id.clone(),
                        None => empty_key(&page, key),
                    };
                    self.keep_picture(id, picture, cx)
                }
            };
        }
        if is_new {
            cx.notify();
        }
    }

    fn hear_status(&mut self, status: Status, cx: &mut Context<Self>) {
        if let Some(deck) = status.layout() {
            self.shape = Shape::of(deck);
        }
        self.document.set_grid(self.shape.grid());
        let place = (status.profile.clone(), status.page.clone());
        let is_new = self.on_deck.as_ref() != Some(&place);
        self.on_deck = Some(place.clone());
        let is_open = self.open_ids() == place;
        if is_open {
            self.asked = None;
        }
        let waits = self.asked.is_some_and(|at| at.elapsed() < PAGE_SETTLES);
        // The deck went to another page, for example with a key. The window follows.
        if is_new && !is_open && !waits && self.document.open(&place.0, Some(&place.1)) {
            self.page_changed(cx);
        }
        if !self.brightness_held {
            self.brightness = Some(status.brightness);
        }
        self.status = Some(status);
    }

    fn open_ids(&self) -> (String, String) {
        let profile = self.document.profile().map(|profile| profile.id.clone());
        let page = self.document.page().map(|page| page.id.clone());
        (profile.unwrap_or_default(), page.unwrap_or_default())
    }

    fn page_on_deck(&self) -> Option<Rc<Page>> {
        let (profile, page) = self.on_deck.as_ref()?;
        self.document.saved_page(profile, page)
    }

    /// The parts of the strip picture that belong to the widgets. Whether one looks new.
    fn cut_strip(&mut self, cx: &mut Context<Self>) -> bool {
        let mut is_new = false;
        let Some(picture) = self.strip_picture.take() else {
            return is_new;
        };
        // What a panel covers keeps its last picture.
        let page = self.page_on_deck().filter(|_| self.panel.is_none());
        let widgets: Vec<_> = page.map_or_else(Vec::new, |page| {
            let widgets = page.strip.iter();
            widgets
                .map(|widget| (widget.item.id.clone(), widget.x, widget.width))
                .collect()
        });
        for (id, x, width) in widgets {
            let x = x.min(picture.width());
            let width = width.min(picture.width() - x);
            let part = image::imageops::crop_imm(&picture, x, 0, width, picture.height());
            is_new |= self.keep_picture(id, part.to_image(), cx);
        }
        if let Some((_, page)) = &self.on_deck {
            is_new |= self.keep_picture(whole_strip(page), picture.clone(), cx);
        }
        self.strip_picture = Some(picture);
        is_new
    }

    /// Whether it is another one than before.
    fn keep_picture(&mut self, id: String, mut pixels: RgbaImage, cx: &mut Context<Self>) -> bool {
        if pixels.width() == 0 || pixels.height() == 0 {
            return false;
        }
        // GPUI wants blue first.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        if self
            .pictures
            .get(&id)
            .is_some_and(|old| old.pixels == pixels)
        {
            return false;
        }
        let image = Arc::new(RenderImage::new(vec![Frame::new(pixels.clone())]));
        if let Some(old) = self.pictures.insert(id, Picture { image, pixels }) {
            drop_picture(old, cx);
        }
        true
    }

    fn pressed_on_deck(&mut self, press: Press, cx: &mut Context<Self>) {
        if !self.settings.select_on_press || self.settings_open.is_some() {
            return;
        }
        let spot = match press {
            Press::KeyDown { key } => Spot::Key(key),
            Press::DialDown { dial } | Press::DialTurn { dial, .. } => self.spot_of_dial(dial),
            Press::Tap { x, .. } => {
                let page = self.document.page();
                match page.and_then(|page| page.widget_at(x)) {
                    Some(widget) => Spot::Widget(widget.item.id.clone()),
                    None => Spot::Gap(x),
                }
            }
            _ => return,
        };
        if self.selected != [spot.clone()] {
            self.select(vec![spot], cx);
        }
    }

    /// After every change of the document.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.keep_selection();
        self.release_branch();
        self.refresh_fields(cx);
        let icons: Vec<String> = self.document.page().map_or_else(Vec::new, |page| {
            let icons = page.items().filter_map(|item| item.look.icon.clone());
            icons.collect()
        });
        self.icons.want(icons.iter().map(String::as_str), cx);
        self.plan_soundboard(cx);
        if self.connection == Connection::Online {
            let place = Some(self.open_ids());
            let waits = self.asked.is_some_and(|at| at.elapsed() < PAGE_SETTLES);
            if self.on_deck.is_some() && self.on_deck != place && !waits {
                self.show_on_deck(cx);
            }
            let has_routines = !self.document.unsaved_routines().is_empty();
            if has_routines || !self.document.unsaved().is_empty() {
                self.saving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SAVE_AFTER).await;
                    this.update(cx, |this, cx| this.save_now(cx)).ok();
                }));
            }
        }
        cx.notify();
    }

    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        if self.connection != Connection::Online {
            return;
        }
        for change in self.document.unsaved() {
            match change {
                Change::Save(profile) => {
                    if self.sent.get(&profile.id) == Some(&profile) {
                        continue;
                    }
                    self.send_code(&profile, cx);
                    self.link.send(Call::SaveProfile((*profile).clone()));
                    self.document.sent(Arc::clone(&profile));
                    self.sent.insert(profile.id.clone(), profile);
                }
                Change::Delete(id) => self.link.send(Call::DeleteProfile { id }),
            }
        }
        self.save_routines(cx);
    }

    /// The deck shows the page that is open here. New pages have to be saved first.
    fn show_on_deck(&mut self, cx: &mut Context<Self>) {
        self.save_now(cx);
        let (profile, page) = self.open_ids();
        if page.is_empty() {
            return;
        }
        let shown = self.on_deck.as_ref();
        if shown.is_none_or(|(shown, _)| *shown != profile) {
            self.link
                .send(Call::Command(Command::Profile { id: profile }));
        }
        self.link.send(Call::Command(Command::Page { id: page }));
        self.asked = Some(Instant::now());
    }

    fn page_changed(&mut self, cx: &mut Context<Self>) {
        let first = vec![Spot::Key(0)];
        self.selected = first;
        self.resizing = None;
        self.spanning = None;
        self.changed(cx);
    }

    fn open(&mut self, profile: &str, page: Option<&str>, cx: &mut Context<Self>) {
        self.settings_open = None;
        if self.document.open(profile, page) {
            self.asked = None;
            self.page_changed(cx);
        }
        cx.notify();
    }

    fn open_page(&mut self, page: &str, cx: &mut Context<Self>) {
        let (profile, _) = self.open_ids();
        self.open(&profile, Some(page), cx);
    }

    fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let (_, open) = self.open_ids();
        let level = self.document.level();
        let count = level.len() as isize;
        if let Some(ix) = level.iter().position(|page| page.id == open) {
            let next = (ix as isize + by).rem_euclid(count) as usize;
            let id = level[next].id.clone();
            self.open_page(&id, cx);
        }
    }

    // Messages

    fn tell(&mut self, text: impl Into<SharedString>, is_problem: bool, cx: &mut Context<Self>) {
        self.notice = Some(Notice {
            text: text.into(),
            is_problem,
            file: None,
            adds: None,
        });
        self.end_notice_after(NOTICE_SHOWN, cx);
        cx.notify();
    }

    /// Stays longer, because there is something to click.
    fn tell_saved(&mut self, text: String, file: Option<PathBuf>, cx: &mut Context<Self>) {
        self.tell(text, false, cx);
        if let Some(notice) = self.notice.as_mut().filter(|_| file.is_some()) {
            notice.file = file;
            self.end_notice_after(NOTICE_SHOWN * 2, cx);
        }
    }

    fn end_notice_after(&mut self, time: Duration, cx: &mut Context<Self>) {
        self.notice_ends = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn tell_problem(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.tell(text, true, cx);
    }

    // Items

    fn info(&self, action: &str) -> Option<&ActionInfo> {
        if action == crate::document::SCRIPT {
            return Some(&routines::SCRIPT_INFO);
        }
        let mut plugins = self.plugin_items.iter();
        let mut actions = self.actions.iter().chain(&self.condition_infos);
        actions
            .find(|info| info.id == action)
            .or_else(|| Some(&plugins.find(|(_, info)| info.id == action)?.1))
    }

    fn name_of(&self, item: &Item) -> String {
        if item.action == crate::document::SCRIPT {
            return item.look.title.clone().unwrap_or_default();
        }
        let info = self.info(&item.action);
        info.map_or_else(|| item.action.clone(), |info| info.name.clone())
    }

    /// An action whose plugin is missing stays where it is.
    fn fits(actions: &[ActionInfo], item: &Item, place: Place) -> bool {
        let mut actions = actions.iter();
        actions
            .find(|info| info.id == item.action)
            .is_some_and(|info| info.places.contains(&place))
    }

    fn width_of(actions: &[ActionInfo], action: &str) -> u32 {
        let mut actions = actions.iter();
        actions
            .find(|info| info.id == action)
            .map_or(200, |info| info.width.max(strip::MIN_WIDTH))
    }

    fn chosen_keys(&self) -> Vec<u8> {
        let keys = self.selected.iter().filter_map(|spot| match spot {
            Spot::Key(key) => Some(*key),
            _ => None,
        });
        keys.collect()
    }

    fn item(&self, spot: &Spot) -> Option<&Item> {
        spot::item(self.document.page()?, spot)
    }

    /// The one item that the settings below the deck belong to.
    fn only_item(&self) -> Option<&Item> {
        match self.selected.as_slice() {
            [spot] => self.item(spot),
            _ => None,
        }
    }

    fn spot_of_dial(&self, dial: u8) -> Spot {
        let page = self.document.page();
        let widget = page.and_then(|page| {
            let mut widgets = page.strip.iter();
            widgets.find(|widget| widget.dials.contains(&dial))
        });
        widget.map_or(Spot::Dial(dial), |widget| {
            Spot::Widget(widget.item.id.clone())
        })
    }

    fn select(&mut self, spots: Vec<Spot>, cx: &mut Context<Self>) {
        self.selected = spots;
        self.document.end_field();
        self.inspector_scroll = ScrollHandle::new();
        self.keep_selection();
        self.release_branch();
        self.refresh_fields(cx);
        cx.notify();
    }

    fn click(
        &mut self,
        spot: Spot,
        modifiers: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.deck_focus, cx);
        let mut selected = self.selected.clone();
        if modifiers.control {
            match selected.iter().position(|other| *other == spot) {
                Some(ix) if selected.len() > 1 => {
                    selected.remove(ix);
                }
                Some(_) => {}
                None => selected.push(spot),
            }
        } else if modifiers.shift
            && let (Some(Spot::Key(from)), Spot::Key(to)) = (selected.first(), &spot)
        {
            selected = self.keys_between(*from, *to);
        } else {
            selected = vec![spot];
        }
        self.select(selected, cx);
    }

    /// The rectangle of keys with these two in its corners. The last one is `to`.
    fn keys_between(&self, from: u8, to: u8) -> Vec<Spot> {
        let (columns, rows) = self.shape.distance(from, to);
        let range = |by: i32| if by < 0 { by..=0 } else { 0..=by };
        let mut keys: Vec<u8> = range(rows)
            .flat_map(|row| range(columns).map(move |column| (column, row)))
            .filter_map(|(column, row)| self.shape.key_beside(from, column, row))
            .filter(|key| *key != from && *key != to)
            .collect();
        keys.insert(0, from);
        if to != from {
            keys.push(to);
        }
        keys.into_iter().map(Spot::Key).collect()
    }

    /// Drops what is not there any more.
    fn keep_selection(&mut self) {
        let shape = self.shape;
        let mut selected: Vec<Spot> = Vec::new();
        for spot in &self.selected {
            let spot = self.owner_spot(spot);
            if !selected.contains(&spot) {
                selected.push(spot);
            }
        }
        self.selected = selected;
        if let Some(page) = self.document.page() {
            self.selected.retain(|spot| match spot {
                Spot::Key(key) => *key < shape.keys(),
                Spot::Dial(dial) => *dial < shape.dials,
                Spot::Widget(_) => spot::item(page, spot).is_some(),
                Spot::Background => shape.strip.is_some(),
                Spot::Gap(x) => shape.strip.is_some_and(|strip| {
                    let mut gaps = strip::gaps(page, strip, None).into_iter();
                    gaps.any(|(from, to)| to - from >= strip::MIN_WIDTH && (from..=to).contains(x))
                }),
            });
        }
    }

    /// A click on empty space around the keys.
    fn click_nothing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closes_popup {
            window.focus(&self.deck_focus, cx);
            self.select(Vec::new(), cx);
        }
    }

    fn mouse_down(&mut self) {
        self.mouse_held = true;
        self.closes_popup = self.menu.is_some()
            || self.icon_picker.is_some()
            || self.color_picker.is_some()
            || self.quick.is_some()
            || self.finder.is_some();
    }

    fn cursor(&self) -> Spot {
        self.selected.last().cloned().unwrap_or(Spot::Key(0))
    }

    /// Puts an action on a place. None: on the selected one.
    fn add(&mut self, action: &ActionInfo, spot: Option<Spot>, cx: &mut Context<Self>) {
        if spot.is_none() && self.selected.is_empty() {
            let text = "Select a key, a dial or a part of the touch strip first.";
            return self.tell_problem(text, cx);
        }
        let spot = spot.unwrap_or_else(|| self.cursor());
        if !action.places.contains(&spot.place()) {
            let place = match spot.place() {
                Place::Key => "a key",
                Place::Dial => "a dial",
                Place::Strip => "the touch strip",
            };
            return self.tell_problem(format!("{} does not fit on {place}.", action.name), cx);
        }
        if toggles::is_toggle_action(action) {
            return self.add_toggle(spot, cx);
        }
        let item = if spot.place() == Place::Strip && spot != Spot::Background {
            hold_menu::new_widget(action)
        } else {
            new_item(action)
        };
        let item = self.answered(action, item);
        let strip = self.shape.strip;
        let width = action.width.max(strip::MIN_WIDTH);
        let new = self
            .document
            .change_page(None, |page| spot::put(page, strip, &spot, item, width));
        self.after_put(new.flatten().into_iter().collect(), cx);
    }

    fn after_put(&mut self, spots: Vec<Spot>, cx: &mut Context<Self>) {
        if spots.is_empty() {
            return self.tell_problem("There is no room on the touch strip.", cx);
        }
        self.selected = spots;
        self.changed(cx);
    }

    fn change_item(&mut self, field: &str, change: impl Fn(&mut Item), cx: &mut Context<Self>) {
        let spots = self.selected.clone();
        self.document.change_page(Some(field), |page| {
            for spot in &spots {
                if let Some(item) = spot::item_mut(page, spot) {
                    change(item);
                }
            }
        });
        self.changed(cx);
    }

    // Keyboard and menus

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.document.undo() {
            self.asked = None;
            self.changed(cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.document.redo() {
            self.asked = None;
            self.changed(cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.document.page() else {
            return;
        };
        let mut copied = spot::copy(page, &self.selected);
        if copied.usrdeck_items.is_empty() {
            return;
        }
        if let Some(profile) = self.document.profile() {
            let items = copied.usrdeck_items.iter().map(|one| &one.item);
            copied.folders = crate::folders::pages_of(profile, items);
        }
        if let Ok(text) = serde_json::to_string(&copied) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.delete(&Delete, window, cx);
    }

    fn on_clipboard(cx: &Context<Self>) -> Option<Copied> {
        let text = cx.read_from_clipboard()?.text()?;
        serde_json::from_str(&text).ok()
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(mut copied) = Self::on_clipboard(cx) else {
            return self.tell_problem("There are no actions on the clipboard.", cx);
        };
        // Folders that are not here any more, or come from another profile.
        let known = |page: &Page| {
            let profile = self.document.profile();
            profile.is_some_and(|profile| profile.page(&page.id).is_some())
        };
        copied.folders.retain(|page| !known(page));
        let mut items: Vec<&mut Item> = copied
            .usrdeck_items
            .iter_mut()
            .map(|one| &mut one.item)
            .collect();
        let folders = crate::folders::renew(&copied.folders, &mut items);
        let new_pages: Vec<String> = folders.iter().map(|page| page.id.clone()).collect();
        self.document.end_field();
        if !folders.is_empty() {
            self.document.change_profile(Some("paste"), |profile| {
                profile.pages.extend(folders);
            });
        }
        let (shape, cursor, actions) = (self.shape, self.cursor(), Rc::clone(&self.actions));
        let field = (!new_pages.is_empty()).then_some("paste");
        let new = self.document.change_page(field, |page| {
            spot::paste(
                page,
                shape,
                &copied,
                &cursor,
                |item| Self::width_of(&actions, &item.action),
                |item, place| Self::fits(&actions, item, place),
            )
        });
        if !new_pages.is_empty() {
            // Without a place for the item nobody could open them.
            self.document.change_profile(field, |profile| {
                let items = profile.pages.iter().flat_map(Page::items);
                let used = crate::folders::pages_of(profile, items);
                profile.pages.retain(|page| {
                    !new_pages.contains(&page.id) || used.iter().any(|one| one.id == page.id)
                });
            });
            self.document.end_field();
        }
        self.after_put(new.unwrap_or_default(), cx);
    }

    fn duplicate(&mut self, _: &Duplicate, _: &mut Window, cx: &mut Context<Self>) {
        let (shape, spots) = (self.shape, self.selected.clone());
        if !spots.iter().any(|spot| self.item(spot).is_some()) {
            return;
        }
        let new = self
            .document
            .change_page(None, |page| spot::duplicate(page, shape, &spots));
        let new = new.unwrap_or_default();
        if new.is_empty() {
            return self.tell_problem("There is no free place left on this page.", cx);
        }
        self.selected = new;
        self.changed(cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let spots = self.selected.clone();
        // The place stays selected, so something else can go there.
        let after = spots.iter().map(|spot| match spot {
            Spot::Widget(id) => {
                let page = self.document.page();
                let widget = page.and_then(|page| page.strip.iter().find(|w| w.item.id == *id));
                Spot::Gap(widget.map_or(0, |widget| widget.x + widget.width / 2))
            }
            other => other.clone(),
        });
        let after = after.collect();
        self.document.change_page(None, |page| {
            for spot in &spots {
                spot::remove(page, spot);
            }
        });
        self.selected = after;
        self.changed(cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.document.page() else {
            return;
        };
        let keys = page.keys.keys().map(|key| Spot::Key(*key));
        let dials = page.dials.keys().map(|dial| Spot::Dial(*dial));
        let widgets = page
            .strip
            .iter()
            .map(|widget| Spot::Widget(widget.item.id.clone()));
        let all: Vec<_> = keys.chain(widgets).chain(dials).collect();
        if !all.is_empty() {
            self.select(all, cx);
        }
    }

    /// Escape: ends whatever is open, one thing at a time.
    fn select_none(&mut self, _: &SelectNone, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            self.hint = None;
        } else if self.install.is_some() {
            self.cancel_install(cx);
        } else if self.renaming.is_some() {
            self.end_rename(false, window, cx);
        } else if self.resizing.take().is_some()
            || self.spanning.take().is_some()
            || self.close_popups(window, cx)
            || self.settings_open.is_none() && self.end_sharing(cx)
        {
        } else if self.settings_open.is_none() && self.leave_soundboard(cx)
            || self.settings_open.take().is_some()
            || !self.deck_focus.is_focused(window)
        {
            window.focus(&self.deck_focus, cx);
        } else {
            // First only the one with the keyboard stays, then none.
            let last = self.selected.split_off(self.selected.len().max(1) - 1);
            let keep = !self.selected.is_empty();
            self.select(if keep { last } else { Vec::new() }, cx);
        }
        cx.notify();
    }

    fn close_popups(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let any = self.menu.is_some()
            || self.icon_picker.is_some()
            || self.color_picker.is_some()
            || self.quick.is_some()
            || self.finder.is_some()
            || self.renaming.is_some();
        self.end_rename(true, window, cx);
        self.drop_popups();
        if any {
            window.focus(&self.deck_focus, cx);
            cx.notify();
        }
        any
    }

    fn drop_popups(&mut self) {
        self.end_hearing();
        self.menu = None;
        self.icon_picker = None;
        self.color_picker = None;
        self.quick = None;
        self.finder = None;
        self.popup.clear();
    }

    /// The place beside the cursor, over the keys, the strip and the dials.
    /// The next key that does not belong to the same item.
    fn key_beside(&self, key: u8, columns: i32, rows: i32) -> Option<u8> {
        let spread = self.spread();
        let mut next = self.shape.key_beside(key, columns, rows)?;
        while spread.owner(next) == key {
            next = self.shape.key_beside(next, columns, rows)?;
        }
        Some(spread.owner(next))
    }

    fn beside(&self, columns: i32, rows: i32) -> Option<Spot> {
        let page = self.document.page()?;
        let cursor = self.cursor();
        let shape = self.shape;
        let grid = shape.strip.map_or(200, |strip| strip.grid.max(1));
        // In pixels of the strip, so columns fit together.
        let middle = match &cursor {
            Spot::Key(key) => u32::from(key % shape.columns) * grid + grid / 2,
            Spot::Dial(dial) => u32::from(*dial) * grid + grid / 2,
            Spot::Gap(x) => *x,
            Spot::Background => 0,
            Spot::Widget(id) => {
                let widget = page.strip.iter().find(|widget| widget.item.id == *id)?;
                widget.x + widget.width / 2
            }
        };
        let column = (middle / grid) as u8;
        let on_strip = |x: u32| match page.widget_at(x) {
            Some(widget) => Spot::Widget(widget.item.id.clone()),
            None => Spot::Gap(x),
        };
        let last_row = || {
            let first = shape.keys().saturating_sub(shape.columns);
            Some(Spot::Key(first + column.min(shape.columns - 1)))
        };
        let dial = || (shape.dials > 0).then(|| Spot::Dial(column.min(shape.dials.max(1) - 1)));
        match &cursor {
            Spot::Key(key) => match self.key_beside(*key, columns, rows) {
                Some(key) => Some(Spot::Key(key)),
                None if rows > 0 && shape.strip.is_some() => Some(on_strip(middle)),
                None if rows > 0 => dial(),
                None => None,
            },
            Spot::Dial(_) if rows < 0 && shape.strip.is_some() => Some(on_strip(middle)),
            Spot::Dial(_) if rows < 0 => last_row(),
            Spot::Dial(at) => {
                let next = i32::from(*at) + columns;
                let inside = rows == 0 && (0..i32::from(shape.dials)).contains(&next);
                inside.then_some(Spot::Dial(next as u8))
            }
            Spot::Widget(_) | Spot::Gap(_) | Spot::Background if rows < 0 => last_row(),
            Spot::Widget(_) | Spot::Gap(_) | Spot::Background if rows > 0 => dial(),
            Spot::Background => None,
            Spot::Widget(_) | Spot::Gap(_) => self.beside_on_strip(page, &cursor, columns),
        }
    }

    /// Widgets and the free parts between them, from left to right.
    fn beside_on_strip(&self, page: &Page, cursor: &Spot, by: i32) -> Option<Spot> {
        let strip = self.shape.strip?;
        let widgets = page
            .strip
            .iter()
            .map(|widget| (widget.x, Spot::Widget(widget.item.id.clone())));
        let gaps = strip::gaps(page, strip, None)
            .into_iter()
            .filter(|(from, to)| to - from >= strip::MIN_WIDTH)
            .flat_map(|(from, to)| {
                let steps = (from..to).step_by(strip.grid.max(1) as usize);
                steps.map(move |x| (x, Spot::Gap(x + (to - x).min(strip.grid) / 2)))
            });
        let mut parts: Vec<_> = widgets.chain(gaps).collect();
        parts.sort_by_key(|(x, _)| *x);
        let at = match cursor {
            Spot::Gap(x) => parts.iter().rposition(|(start, _)| start <= x),
            _ => parts.iter().position(|(_, spot)| spot == cursor),
        };
        let next = at? as i32 + by;
        let next = usize::try_from(next).ok()?;
        parts.get(next).map(|(_, spot)| spot.clone())
    }

    fn go(&mut self, columns: i32, rows: i32, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return self.select(vec![Spot::Key(0)], cx);
        }
        if let Some(spot) = self.beside(columns, rows) {
            self.select(vec![spot], cx);
        }
    }

    fn extend(&mut self, columns: i32, rows: i32, cx: &mut Context<Self>) {
        let Some(spot) = self.beside(columns, rows) else {
            return;
        };
        let spots = match (self.selected.first(), &spot) {
            (Some(Spot::Key(from)), Spot::Key(to)) => self.keys_between(*from, *to),
            _ => {
                let mut spots = self.selected.clone();
                spots.retain(|other| *other != spot);
                spots.push(spot);
                spots
            }
        };
        self.select(spots, cx);
    }

    /// Moves what is selected: keys and dials by one place, a widget by a few pixels.
    fn nudge(&mut self, columns: i32, rows: i32, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.chosen_keys();
        let shape = self.shape;
        if !keys.is_empty() && keys.len() == self.selected.len() {
            let step = ask::Move::Keys {
                keys,
                by: (columns, rows),
                copy: false,
            };
            return self.ask_and_move(step, self.place_of_menu(), window, cx);
        }
        let [spot] = self.selected.as_slice() else {
            return;
        };
        let spot = spot.clone();
        match (&spot, shape.strip) {
            (Spot::Widget(id), Some(_))
                if rows == 0 && self.nudge_whole(id, i64::from(columns) * NUDGE, cx) => {}
            (Spot::Widget(id), Some(strip)) if rows == 0 => {
                self.document.change_page(Some("nudge"), |page| {
                    let widget = page.strip.iter().find(|widget| widget.item.id == *id);
                    let Some((x, width)) = widget.map(|widget| (widget.x, widget.width)) else {
                        return;
                    };
                    let to = i64::from(x) + i64::from(columns) * NUDGE;
                    if let Some(place) = strip::fit(page, strip, to, width, Some(id), false)
                        && place.1 == width
                    {
                        strip::place(page, strip, id, place);
                    }
                });
                self.changed(cx);
            }
            (Spot::Dial(_), _) if rows == 0 => {
                if let Some(to @ Spot::Dial(_)) = self.beside(columns, 0) {
                    let step = ask::Move::One {
                        from: spot,
                        to,
                        copy: false,
                    };
                    self.ask_and_move(step, self.place_of_menu(), window, cx);
                }
            }
            _ => {}
        }
    }

    fn resize_by(&mut self, by: i64, cx: &mut Context<Self>) {
        let (Some(strip), [Spot::Widget(id)]) = (self.shape.strip, self.selected.as_slice()) else {
            return;
        };
        let id = id.clone();
        self.document.change_page(Some("resize"), |page| {
            let widget = page.strip.iter().find(|widget| widget.item.id == id);
            let Some(end) = widget.map(|widget| i64::from(widget.x + widget.width)) else {
                return;
            };
            if let Some(place) = strip::resize(page, strip, &id, Edge::Right, end + by, false) {
                strip::place(page, strip, &id, place);
            }
        });
        self.changed(cx);
    }

    fn move_to(&mut self, from: &Spot, to: &Spot, copy: bool, cx: &mut Context<Self>) {
        let (strip, actions) = (self.shape.strip, Rc::clone(&self.actions));
        let Some(item) = self.item(from).cloned() else {
            return;
        };
        let width = Self::width_of(&actions, &item.action);
        let moved = self.document.change_page(None, |page| {
            spot::move_item(page, strip, from, to, copy, width, |item, place| {
                Self::fits(&actions, item, place)
            })
        });
        match moved.flatten() {
            Some(spot) => {
                // The copy looks the same until the deck has drawn it.
                if copy
                    && let Some(id) = self.item(&spot).map(|item| item.id.clone())
                    && let Some(pixels) = self.pictures.get(&item.id).map(|p| p.pixels.clone())
                {
                    let image = Arc::new(RenderImage::new(vec![Frame::new(pixels.clone())]));
                    self.pictures.insert(id, Picture { image, pixels });
                }
                self.selected = vec![spot];
                self.changed(cx);
            }
            None if from != to => {
                self.tell_problem(format!("{} does not fit there.", self.name_of(&item)), cx);
            }
            None => {}
        }
    }

    /// Enter on the deck: to the list for an empty place, to the title for an item.
    fn edit_item(&mut self, _: &EditItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.only_item().is_some() {
            self.focus_title(window, cx);
        } else {
            self.find_action(&FindAction, window, cx);
        }
    }

    fn find_action(&mut self, _: &FindAction, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = None;
        let search = self.search.clone();
        search.update(cx, |search, cx| {
            search.select_all_text(cx);
            window.focus(&search.focus_handle(cx), cx);
        });
        cx.notify();
    }

    fn close_window(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        // The windows for code hand over what is typed there, and that needs this one free.
        window.defer(cx, move |window, cx| {
            CodeWindow::finish_all(&this, cx);
            this.update(cx, |this, cx| this.save_now(cx)).ok();
            window.remove_window();
        });
    }

    /// Presses an item as if it was done on the deck.
    fn press(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        let calls = match spot {
            Spot::Key(key) => [Press::KeyDown { key: *key }, Press::KeyUp { key: *key }].to_vec(),
            Spot::Dial(dial) => [
                Press::DialDown { dial: *dial },
                Press::DialUp { dial: *dial },
            ]
            .to_vec(),
            Spot::Widget(id) => {
                let page = self.document.page();
                let widget = page.and_then(|page| page.strip.iter().find(|w| w.item.id == *id));
                let Some(widget) = widget else { return };
                let (x, y) = (widget.x + widget.width / 2, self.shape.strip_height / 2);
                vec![Press::Tap { x, y, long: false }]
            }
            Spot::Gap(_) | Spot::Background => return,
        };
        self.save_now(cx);
        for press in calls {
            self.link.send(Call::Input(press));
        }
    }

    // Renaming

    /// Only one name at a time, and nothing else is open meanwhile.
    fn rename(&mut self, what: Renaming, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups(window, cx);
        let name = match &what {
            Renaming::Page(id) => {
                let profile = self.document.profile();
                let page = profile.and_then(|p| p.pages.iter().find(|page| page.id == *id));
                page.map(|page| page.name.clone())
            }
            Renaming::Profile => self.document.profile().map(|profile| profile.name.clone()),
        };
        let input = cx.new(|cx| {
            let mut input = Input::new(name.unwrap_or_default(), "Name", cx);
            input.select_all_text(cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        let heard = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => this.end_rename(true, window, cx),
            InputEvent::Cancel => this.end_rename(false, window, cx),
            // Until the button is up, or the tabs would move away below the mouse.
            InputEvent::Leave if this.mouse_held => this.leave_rename(),
            InputEvent::Leave => this.end_rename(true, window, cx),
            _ => {}
        });
        self.renaming = Some(Rename {
            what,
            input,
            is_left: false,
            _heard: heard,
        });
        cx.notify();
    }

    /// The mouse went down somewhere else. The name is kept when it comes up.
    fn leave_rename(&mut self) {
        if let Some(rename) = &mut self.renaming {
            rename.is_left = true;
        }
    }

    fn end_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Rename { what, input, .. }) = self.renaming.take() else {
            return;
        };
        let name = input.read(cx).text().trim().to_string();
        if keep && !name.is_empty() {
            self.document.change_profile(None, |profile| match what {
                Renaming::Profile => profile.name = name,
                Renaming::Page(id) => {
                    if let Some(page) = profile.pages.iter_mut().find(|page| page.id == id) {
                        page.name = name;
                    }
                }
            });
            self.changed(cx);
        }
        if input.focus_handle(cx).is_focused(window) {
            window.focus(&self.deck_focus, cx);
        }
        cx.notify();
    }

    fn show_menu(
        &mut self,
        items: Vec<menu::Item>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // They share the subscription, so only one of them can be open.
        self.end_rename(true, window, cx);
        self.drop_popups();
        let menu = cx.new(|cx| Menu::new(menu::tidy(items), at, window, cx));
        self.popup = vec![cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.menu = None;
            this.end_hearing();
            cx.notify();
        })];
        self.menu = Some(menu);
        cx.notify();
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.moving) && event.dragging() {
            window.start_window_move();
        }
        // The system keeps the release for itself when it has moved the window.
        if self.mouse_held && event.pressed_button.is_none() {
            self.mouse_released(window, cx);
        }
        if self.resizing.is_some() {
            if event.dragging() {
                self.drag_edge(event.position, event.modifiers.shift, cx);
            } else {
                self.end_resize(cx);
            }
        }
        if self.spanning.is_some() {
            if event.dragging() {
                self.drag_span(event.position, cx);
            } else {
                self.end_span(cx);
            }
        }
        if self.brightness_held {
            if event.dragging() {
                self.drag_brightness(event.position, cx);
            } else {
                self.brightness_held = false;
            }
        }
    }

    /// Before anybody else hears of it, so a click finds the name already saved.
    fn mouse_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mouse_held = false;
        if self.renaming.as_ref().is_some_and(|rename| rename.is_left) {
            self.end_rename(true, window, cx);
        }
        // A press on something without focus gives it to the window, where the arrows do nothing.
        if self.focus.is_focused(window) {
            window.focus(&self.deck_focus, cx);
        }
    }

    fn mouse_up(&mut self, cx: &mut Context<Self>) {
        self.moving = false;
        self.brightness_held = false;
        self.end_resize(cx);
        self.end_span(cx);
    }

    fn strip(&self) -> Option<Strip> {
        self.shape.strip
    }
}

/// From one look at the pictures of the deck to the next.
const PICTURES: Duration = Duration::from_millis(50);

/// How far Alt and an arrow key move a widget.
const NUDGE: i64 = 10;

/// With the defaults of its fields, so the action never has to guess.
/// An item without an action. The daemon draws it and leaves it at that.
fn only_a_look() -> ActionInfo {
    ActionInfo {
        id: String::new(),
        name: "Picture or text".into(),
        category: "Look".into(),
        note: "Shows its icon, title and colors, and a press does nothing".into(),
        icon: "ph-bold:text-aa".into(),
        places: vec![Place::Key, Place::Strip],
        width: 200,
        fields: Vec::new(),
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: true,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    }
}

fn new_item(action: &ActionInfo) -> Item {
    let settings = action
        .fields
        .iter()
        .filter(|field| !field.default.is_null())
        .map(|field| (field.key.clone(), field.default.clone()))
        .collect();
    Item {
        id: spot::new_id(),
        action: action.id.clone(),
        settings: serde_json::Value::Object(settings),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    }
}

/// The name of the picture on a key without an item.
fn empty_key(page: &Page, key: u8) -> String {
    match page.show_on_key(key) {
        // The picture of the slide shows through.
        Some(show) => format!("{} {key}", show.id),
        // Something else is linked to it.
        None => format!("key {key} of {}", page.id),
    }
}

/// The name of the picture of everything on the strip.
fn whole_strip(page: &str) -> String {
    format!("strip of {page}")
}

/// The frame that is being drawn may still use it.
fn drop_picture(picture: Picture, cx: &mut Context<Editor>) {
    cx.defer(move |cx| cx.drop_image(picture.image, None));
}

#[cfg(all(test, target_os = "linux"))]
#[path = "shots.rs"]
mod shots;
#[cfg(test)]
#[path = "editor_tests.rs"]
pub mod tests;
