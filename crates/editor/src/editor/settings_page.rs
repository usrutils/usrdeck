// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings of the editor and the deck. They are saved as soon as they change.

use std::path::PathBuf;
use std::sync::LazyLock;

use gpui::{
    AnyElement, Div, FontWeight, Image, ImageFormat, KeyDownEvent, MouseButton, MouseDownEvent,
    Stateful, canvas, div, img, relative,
};
use usrdeck_core::crash;
use usrdeck_core::deck::DeckSettings;
use usrdeck_core::ipc::{RATES, SLOW_RATES};
use usrdeck_core::signal::{DigitAnimation, TimeSignal};
use usrdeck_core::units::{Data, Distance, Rain, Temperature, Units, Wind};
use usrdeck_core::version::version;

use super::inspector::font_button;
use super::statistics::facts_list;
use super::view::panel;
use super::*;
use crate::icon::Icon;
use crate::settings::{Logo, ThemeChoice};
use crate::system;
use crate::theme::{MONO, Theme};
use crate::widgets::{
    action_button, button, keyboard, mono, reset_slot, segment, segments, setting, setting_label,
    setting_row, settings_panel, switch, wide_setting, window_glyph,
};

const CONTENT: f32 = 760.;
/// Below this width the controls go under their names.
const NARROW: f32 = 860.;

/// Equally light, with a contrast of at least 4 on the dark and on the light page.
const ACCENTS: [(&str, &str); 7] = [
    ("Teal", "#068888"),
    ("Blue", "#0d7dd4"),
    ("Violet", "#8b61e3"),
    ("Pink", "#cf4491"),
    ("Orange", "#c25e13"),
    ("Gold", "#9b7405"),
    ("Gray", "#7a7a7a"),
];

const LINKS: [(&str, &str, &str); 5] = [
    ("Website", "deck.usrutils.org", env!("CARGO_PKG_HOMEPAGE")),
    ("usrutils", "usrutils.org", "https://usrutils.org"),
    (
        "GitHub",
        "github.com/usrutils/usrdeck",
        env!("CARGO_PKG_REPOSITORY"),
    ),
    (
        "Report a problem",
        "github.com/usrutils/usrdeck/issues",
        concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"),
    ),
    (
        "License",
        "EUPL 1.2",
        concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/LICENSE"),
    ),
];

/// The names and licenses of everything from others. Only packages have the file: next to the programs
/// on Windows, and in the same prefix on Linux.
fn licenses_of_others() -> Option<PathBuf> {
    const FILE: &str = "third-party-licenses.txt";
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    let places = [
        folder.join(FILE),
        folder.join("../share/doc/usrdeck").join(FILE),
    ];
    places.into_iter().find(|file| file.is_file())
}

static LOGO_ON_DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    svg_image(include_bytes!(
        "../../../../assets/logo/usrdeck-lockup-on-dark.svg"
    ))
});
static LOGO_ON_LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
    svg_image(include_bytes!(
        "../../../../assets/logo/usrdeck-lockup-on-light.svg"
    ))
});

fn svg_image(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Category {
    Appearance,
    Deck,
    Details,
    Routines,
    Statistics,
    Plugins,
    Shortcuts,
    About,
}

pub(super) fn usrdeck_logo(theme: Theme) -> &'static Arc<Image> {
    if theme.dark {
        &LOGO_ON_DARK
    } else {
        &LOGO_ON_LIGHT
    }
}

/// Before the control, so all controls end at the same edge. Below the name there is no such edge.
pub(super) fn with_reset(control: impl IntoElement, back: Stateful<Div>, narrow: bool) -> Div {
    div()
        .when(narrow, |row| row.flex_row_reverse())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .child(back)
        .child(control)
}

/// The first of the options is the usual one.
pub(super) fn choice_row<T: Clone + std::marker::Copy + PartialEq + 'static, const N: usize>(
    title: &'static str,
    note: &'static str,
    options: [(&'static str, T); N],
    current: T,
    set: fn(&mut DaemonSettings, T),
    place: (bool, Theme),
    cx: &mut Context<Editor>,
) -> AnyElement {
    choice_row_of(title, (note, 0), options, current, set, place, cx)
}

/// `usual` is the place of the default in `options`.
pub(super) fn choice_row_of<T: Clone + std::marker::Copy + PartialEq + 'static, const N: usize>(
    title: &'static str,
    (note, usual): (&'static str, usize),
    options: [(&'static str, T); N],
    current: T,
    set: fn(&mut DaemonSettings, T),
    (narrow, theme): (bool, Theme),
    cx: &mut Context<Editor>,
) -> AnyElement {
    let (usual, first) = options[usual];
    let control = segments(title, theme).children(options.map(|(name, value)| {
        segment(name, value == current, theme)
            .debug_selector(|| format!("{title} {name}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change_daemon(|settings| set(settings, value), cx);
            }))
    }));
    let back = reset_slot(
        format!("reset {title}"),
        (current != first).then(|| usual.into()),
        theme,
        cx.listener(move |this, _, _, cx| {
            this.change_daemon(|settings| set(settings, first), cx);
        }),
    );
    wide_setting(
        title,
        note,
        with_reset(control, back, narrow),
        narrow,
        theme,
    )
    .into_any_element()
}

/// What the system does not know about this window.
fn window_facts(theme: Theme, window: &Window) -> Vec<(&'static str, String)> {
    let mut facts = Vec::new();
    if let Some(gpu) = window.gpu_specs() {
        let by_cpu = if gpu.is_software_emulated {
            ", drawn by the CPU"
        } else {
            ""
        };
        facts.push(("Graphics", format!("{}{by_cpu}", gpu.device_name)));
        let driver = [gpu.driver_name, gpu.driver_info];
        let driver = driver.into_iter().filter(|text| !text.is_empty());
        let driver = driver.collect::<Vec<_>>().join(" ");
        if !driver.is_empty() {
            facts.push(("Driver", driver));
        }
    }
    let size = window.viewport_size();
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    let scale = window.scale_factor();
    facts.push(("Window", format!("{width:.0} x {height:.0}, scale {scale}")));
    facts.push(("Theme", if theme.dark { "dark" } else { "light" }.into()));
    facts
}

impl Category {
    const ALL: [Self; 8] = [
        Self::Appearance,
        Self::Deck,
        Self::Details,
        Self::Routines,
        Self::Statistics,
        Self::Plugins,
        Self::Shortcuts,
        Self::About,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Deck => "Deck",
            Self::Details => "About this deck",
            Self::Routines => "Routines",
            Self::Statistics => "Statistics",
            Self::Plugins => "Plugins",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Palette,
            Self::Deck => Icon::SquaresFour,
            Self::Details => Icon::HardDrives,
            Self::Routines => Icon::Lightning,
            Self::Statistics => Icon::ChartBar,
            Self::Plugins => Icon::PuzzlePiece,
            Self::Shortcuts => Icon::Keyboard,
            Self::About => Icon::Info,
        }
    }
}

/// None: not a color. An empty field means the green of usrdeck.
fn read_accent(text: &str) -> Option<Option<String>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(None);
    }
    let text = format!("#{}", text.trim_start_matches('#').to_lowercase());
    theme::color(&text).map(|_| Some(text))
}

impl Editor {
    pub(super) fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        if self.install.is_some() {
            return;
        }
        if self.settings_open.is_some() {
            self.settings_open = None;
            self.asks = None;
            cx.notify();
        } else {
            self.open_settings(Category::Appearance, cx);
        }
    }

    pub(super) fn open_settings(&mut self, category: Category, cx: &mut Context<Self>) {
        self.settings_open = Some(category);
        self.deletes_statistics = false;
        self.removes_plugin = None;
        self.shelf.is_open = false;
        self.routines.open = None;
        self.look_at_autostart(cx);
        self.refresh_fields(cx);
        if category == Category::Appearance {
            self.count_unused(cx);
        }
        if category == Category::Deck {
            self.ask_for_notice_apps();
            self.link.send(Call::Winter);
        }
        let every = match category {
            Category::Details => Duration::from_secs(1),
            Category::Statistics => Duration::from_secs(10),
            _ => {
                self.asks = None;
                cx.notify();
                return;
            }
        };
        self.asks = Some(cx.spawn(async move |this, cx| {
            loop {
                let is_open = this.update(cx, |this, _| {
                    // The page can close in many ways.
                    let is_open = this.settings_open == Some(category);
                    if is_open && this.connection == Connection::Online {
                        this.link.send(if category == Category::Details {
                            Call::DeckDetails
                        } else {
                            Call::Statistics {
                                year: this.statistics_year,
                            }
                        });
                    }
                    is_open
                });
                if !is_open.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(every).await;
            }
        }));
        cx.notify();
    }

    /// Can be changed outside, so it is read when the settings open.
    fn look_at_autostart(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let on = cx.background_spawn(async { crate::autostart::is_on() });
            let on = on.await;
            this.update(cx, |this, cx| {
                this.autostart = Some(on);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
        cx: &mut Context<Self>,
    ) {
        change(&mut self.settings);
        theme::choose(&self.settings);
        if let Err(error) = settings::save(&self.settings_file, &self.settings) {
            let file = self.settings_file.display();
            self.tell_problem(format!("Cannot save {file}: {error}"), cx);
        }
        // Menus and other views read the theme too.
        cx.refresh_windows();
    }

    /// Settings that the daemon keeps.
    pub(super) fn change_daemon(
        &mut self,
        change: impl FnOnce(&mut DaemonSettings),
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = &mut self.daemon else {
            return;
        };
        let before = settings.clone();
        change(settings);
        if *settings != before {
            self.link.send(Call::SaveSettings(settings.clone()));
            if settings.snow != before.snow {
                self.link.send(Call::Winter);
            }
            cx.notify();
        }
    }

    pub(super) fn hear_settings(&mut self, settings: DaemonSettings, cx: &mut Context<Self>) {
        let accent = settings.accent.clone();
        self.daemon = Some(settings);
        if !self.settings.accent_shared && self.settings.accent.is_some() {
            // Chosen before the daemon could know it.
            self.share_accent(cx);
        } else if accent != self.settings.accent {
            let text = accent.clone().unwrap_or_default();
            self.accent_seen.clone_from(&text);
            self.accent.update(cx, |input, cx| input.set_text(text, cx));
            self.change_settings(
                |settings| {
                    settings.accent = accent;
                    settings.accent_shared = true;
                },
                cx,
            );
        }
    }

    /// The deck draws with the accent color too.
    fn share_accent(&mut self, cx: &mut Context<Self>) {
        let accent = self.settings.accent.clone();
        let is_known = self.daemon.is_some() && self.connection == Connection::Online;
        self.change_settings(|settings| settings.accent_shared = is_known, cx);
        self.change_daemon(|settings| settings.accent = accent, cx);
    }

    pub(super) fn accent_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.accent.read(cx).text().to_string();
        if text == self.accent_seen {
            return;
        }
        self.accent_seen.clone_from(&text);
        match read_accent(&text) {
            Some(accent) if accent != self.settings.accent => {
                self.change_settings(|settings| settings.accent = accent, cx);
                self.share_accent(cx);
            }
            Some(_) => {}
            None => {
                let input = self.accent.clone();
                input.update(cx, |input, cx| input.set_error(true, cx));
            }
        }
    }

    fn set_accent(&mut self, accent: Option<&str>, cx: &mut Context<Self>) {
        let text = accent.unwrap_or_default().to_string();
        self.accent_seen.clone_from(&text);
        self.accent.update(cx, |input, cx| input.set_text(text, cx));
        let accent = accent.map(String::from);
        self.change_settings(|settings| settings.accent = accent, cx);
        self.share_accent(cx);
    }

    fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        self.autostart = Some(on);
        cx.spawn(async move |this, cx| {
            let set = cx.background_spawn(async move { crate::autostart::set(on) });
            let result = set.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.autostart = Some(!on);
                    this.tell_problem(format!("Cannot change this: {error}"), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_brightness(&mut self, value: u8, cx: &mut Context<Self>) {
        if self.brightness != Some(value) {
            self.brightness = Some(value);
            self.link.send(Call::Command(Command::Brightness { value }));
            cx.notify();
        }
    }

    pub(super) fn drag_brightness(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = self.brightness_bounds.get();
        if bounds.size.width > px(0.) {
            let part = ((at.x - bounds.left()) / bounds.size.width).clamp(0., 1.);
            self.set_brightness((part * 100.).round() as u8, cx);
        }
    }

    // Drawing

    pub(super) fn settings_page(
        &self,
        open: Category,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let narrow = f32::from(window.viewport_size().width) < NARROW;
        let rows = match open {
            Category::Appearance => self.appearance(narrow, theme, cx),
            Category::Deck => self.deck_settings(narrow, theme, cx),
            Category::Details => self.details_page(theme, cx),
            Category::Routines => self.routines_page(theme, window, cx),
            Category::Statistics => self.statistics_page(narrow, theme, cx),
            Category::Plugins => self.plugin_list(theme, window, cx),
            // It has its own head, which stays while the commands scroll.
            Category::Shortcuts => Vec::new(),
            Category::About => self.about(theme, window, cx),
        };
        let content = div()
            .w_full()
            .max_w(px(CONTENT))
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(16.))
            .child(
                mono(open.name())
                    .text_size(px(18.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::BOLD),
            )
            .children(rows);
        let body = div()
            // Each category keeps its own scroll position.
            .id(("settings body", open as usize))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(24.))
            .flex()
            .flex_col()
            .child(crate::motion::fade_in(content, ("category", open as usize)));
        let body = match open {
            Category::Shortcuts => self.shortcuts.clone().into_any_element(),
            _ => body.into_any_element(),
        };
        let page = panel(theme).mx(px(8.)).child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.categories(open, theme, cx))
                .child(body),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(page)
            .into_any_element()
    }

    fn categories(&self, open: Category, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        // An older daemon has no routines.
        let has_routines = self.routines.is_there || open == Category::Routines;
        let shown = Category::ALL.into_iter();
        let shown = shown.filter(|category| *category != Category::Routines || has_routines);
        let items = shown.map(|category| {
            let is_open = open == category;
            let color = if is_open { theme.accent } else { theme.muted };
            let item = div()
                .id(category.name())
                .debug_selector(|| format!("settings {}", category.name()))
                .h(px(34.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .map(|item| {
                    if is_open {
                        item.bg(theme.hover)
                    } else {
                        item.bg(theme.panel)
                            .text_color(theme.muted)
                            .hover(|item| item.bg(theme.raised).text_color(theme.text))
                    }
                })
                .child(category.icon().draw(16., color))
                .child(category.name())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_settings(category, cx);
                }));
            keyboard(item, theme)
        });
        let items: Vec<_> = items.collect();
        let back = div()
            .id("back to the deck")
            .debug_selector(|| "back to the deck".into())
            .h(px(34.))
            .mb(px(10.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
            .bg(theme.panel)
            .text_color(theme.muted)
            .cursor_pointer()
            .hover(|item| item.bg(theme.raised).text_color(theme.text))
            .child(Icon::ArrowLeft.draw(16., theme.muted))
            .child("Back")
            .on_click(cx.listener(|this, _, window, cx| {
                this.settings_open = None;
                window.focus(&this.deck_focus, cx);
                cx.notify();
            }));
        div()
            .id("categories")
            .w(px(180.))
            .flex_none()
            .px(px(8.))
            .py(px(20.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scroll()
            .border_r_1()
            .border_color(theme.border)
            .child(keyboard(back, theme))
            .children(items)
    }

    fn appearance(&self, narrow: bool, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let themes = [
            ("System", ThemeChoice::System),
            ("Light", ThemeChoice::Light),
            ("Dark", ThemeChoice::Dark),
        ];
        let choice = segments("themes", theme).children(themes.map(|(name, value)| {
            segment(name, value == self.settings.theme, theme).on_click(cx.listener(
                move |this, _, _, cx| this.change_settings(|settings| settings.theme = value, cx),
            ))
        }));
        let logos = [
            ("#usrdeck", Logo::Full),
            ("#u", Logo::Short),
            ("None", Logo::None),
        ];
        let logo = segments("logos", theme).children(logos.map(|(name, value)| {
            segment(name, value == self.settings.logo, theme).on_click(cx.listener(
                move |this, _, _, cx| this.change_settings(|settings| settings.logo = value, cx),
            ))
        }));
        let rows = vec![
            wide_setting("Theme", system::THEME_OF_SYSTEM, choice, narrow, theme)
                .into_any_element(),
            wide_setting("Logo", "At the top left of the window", logo, narrow, theme)
                .into_any_element(),
            wide_setting(
                "Accent color",
                "For what is selected or active",
                with_reset(
                    self.accents(theme, cx),
                    reset_slot(
                        "reset accent of all",
                        self.settings
                            .accent
                            .is_some()
                            .then(|| "usrdeck green".into()),
                        theme,
                        cx.listener(|this, _, _, cx| this.set_accent(None, cx)),
                    ),
                    narrow,
                ),
                narrow,
                theme,
            )
            .into_any_element(),
        ];
        vec![
            settings_panel(rows, theme).into_any_element(),
            settings_panel(vec![self.unused_row(theme, cx)], theme).into_any_element(),
        ]
    }

    fn accents(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let current = self.settings.accent.as_deref();
        let green = Theme::usrdeck_green(theme.dark);
        let swatches = std::iter::once(("usrdeck green", None))
            .chain(ACCENTS.map(|(name, hex)| (name, Some(hex))))
            .map(|(name, hex)| {
                let chosen = current == hex;
                let swatch = div()
                    .id(name)
                    .debug_selector(|| format!("accent {name}"))
                    .size(px(26.))
                    .flex_none()
                    .p(px(3.))
                    .rounded(px(5.))
                    .bg(theme.raised)
                    .border_2()
                    .border_color(if chosen { theme.text } else { theme.raised })
                    .cursor_pointer()
                    .when(!chosen, |swatch| {
                        swatch.hover(|swatch| swatch.border_color(theme.track))
                    })
                    .child(
                        div()
                            .size_full()
                            .rounded(px(2.))
                            .bg(hex.and_then(theme::color).unwrap_or(green)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_accent(hex, cx)));
                keyboard(swatch, theme)
            });
        let swatches: Vec<_> = swatches.collect();
        let field = div()
            .id("accent field")
            .debug_selector(|| "accent field".into())
            .h(px(34.))
            .w(px(88.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.track)
            .font_family(MONO)
            .text_size(px(12.))
            .child(self.accent.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .child(div().flex().gap(px(2.)).children(swatches))
            .child(field)
    }

    fn deck_settings(&self, narrow: bool, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let follows = self.settings.select_on_press;
        let follow = keyboard(switch("select on press", follows, theme), theme).on_click(
            cx.listener(move |this, _, _, cx| {
                this.change_settings(|settings| settings.select_on_press = !follows, cx);
            }),
        );
        let starts = self.autostart.unwrap_or_default();
        let start = keyboard(switch("autostart", starts, theme), theme)
            .on_click(cx.listener(move |this, _, _, cx| this.set_autostart(!starts, cx)));
        let mut rows = vec![
            self.brightness_row(theme, cx),
            setting(
                "Select on press",
                "A press on the deck selects that key, dial or widget here",
                theme,
            )
            .child(follow)
            .into_any_element(),
            setting(
                system::START,
                "The deck works after you log in, without this window",
                theme,
            )
            .child(start)
            .into_any_element(),
        ];
        let mut parts = Vec::new();
        if let Some(daemon) = &self.daemon {
            let tray = daemon.tray;
            let control = keyboard(switch("tray", tray, theme), theme).on_click(cx.listener(
                move |this, _, _, cx| this.change_daemon(|settings| settings.tray = !tray, cx),
            ));
            rows.push(
                setting("Tray icon", "With the profiles in its menu", theme)
                    .child(control)
                    .into_any_element(),
            );
            parts.push(self.picture_rates(daemon, narrow, theme, cx));
            parts.push(self.effects(daemon, narrow, theme, cx));
            parts.push(self.time_signal(daemon, narrow, theme, cx));
            parts.extend(self.notice_settings(narrow, theme, cx));
            parts.extend(self.snow_settings(narrow, theme, cx));
            parts.extend(self.standby_settings(narrow, theme, cx));
            parts.extend(self.closed_settings(narrow, theme, cx));
            parts.push(self.fonts(daemon, theme, cx));
            parts.push(self.units(daemon, narrow, theme, cx));
        }
        parts.insert(0, settings_panel(rows, theme).into_any_element());
        parts
    }

    /// Fewer pictures leave more of the computer to others.
    fn picture_rates(
        &self,
        daemon: &DaemonSettings,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let default = DaemonSettings::default();
        let rate = daemon.pictures_per_second;
        let rates = segments("rates", theme).children(RATES.map(|value| {
            segment(value.to_string(), value == rate, theme)
                .debug_selector(|| format!("rate {value}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_daemon(|settings| settings.pictures_per_second = value, cx);
                }))
        }));
        let back = reset_slot(
            "reset rate",
            (rate != default.pictures_per_second).then(|| default.pictures_per_second.to_string()),
            theme,
            cx.listener(move |this, _, _, cx| {
                let rate = DaemonSettings::default().pictures_per_second;
                this.change_daemon(|settings| settings.pictures_per_second = rate, cx);
            }),
        );
        let mut rows = vec![
            wide_setting(
                "Pictures per second",
                "The most that a key or the touch strip gets",
                with_reset(rates, back, narrow),
                narrow,
                theme,
            )
            .into_any_element(),
        ];
        let slows = daemon.slow_when_busy;
        let slow = keyboard(switch("slow when busy", slows, theme), theme).on_click(cx.listener(
            move |this, _, _, cx| {
                this.change_daemon(|settings| settings.slow_when_busy = !slows, cx);
            },
        ));
        rows.push(
            setting(
                "Fewer pictures when the computer is busy",
                "Leaves more of the processor to other programs",
                theme,
            )
            .child(slow)
            .into_any_element(),
        );
        if slows {
            let slow = daemon.slow_rate;
            let slower = segments("slow rates", theme).children(SLOW_RATES.map(|value| {
                segment(value.to_string(), value == slow, theme)
                    .debug_selector(|| format!("slow rate {value}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_daemon(|settings| settings.slow_rate = value, cx);
                    }))
            }));
            let back = reset_slot(
                "reset slow rate",
                (slow != default.slow_rate).then(|| default.slow_rate.to_string()),
                theme,
                cx.listener(|this, _, _, cx| {
                    let rate = DaemonSettings::default().slow_rate;
                    this.change_daemon(|settings| settings.slow_rate = rate, cx);
                }),
            );
            rows.push(
                wide_setting(
                    "Pictures per second when busy",
                    "Never more than when it is not busy",
                    with_reset(slower, back, narrow),
                    narrow,
                    theme,
                )
                .into_any_element(),
            );
            let current = daemon.busy_limit;
            let mut limits = vec![50, 60, 70, 80, 90];
            // Written by hand or by a plugin.
            if !limits.contains(&current) {
                limits.push(current);
                limits.sort_unstable();
            }
            let limits = segments("limits", theme).children(limits.into_iter().map(|value| {
                segment(format!("{value} %"), value == current, theme)
                    .debug_selector(|| format!("limit {value}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_daemon(|settings| settings.busy_limit = value, cx);
                    }))
            }));
            let back = reset_slot(
                "reset limit",
                (current != default.busy_limit).then(|| format!("{} %", default.busy_limit)),
                theme,
                cx.listener(|this, _, _, cx| {
                    let limit = DaemonSettings::default().busy_limit;
                    this.change_daemon(|settings| settings.busy_limit = limit, cx);
                }),
            );
            rows.push(
                wide_setting(
                    "Busy from",
                    "Use of the whole processor",
                    with_reset(limits, back, narrow),
                    narrow,
                    theme,
                )
                .into_any_element(),
            );
        }
        settings_panel(rows, theme).into_any_element()
    }

    /// The time over the deck before an hour.
    fn time_signal(
        &self,
        daemon: &DaemonSettings,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = vec![choice_row(
            "Announce the time",
            "Large on the deck, shortly before it changes",
            [
                ("Off", TimeSignal::Off),
                ("Hour", TimeSignal::Hour),
                ("Half hour", TimeSignal::HalfHour),
                ("Quarter", TimeSignal::Quarter),
            ],
            daemon.time_signal,
            |settings, value| settings.time_signal = value,
            (narrow, theme),
            cx,
        )];
        if daemon.time_signal != TimeSignal::Off {
            rows.push(choice_row_of(
                "Seconds before",
                ("How early the time shows", 2),
                [
                    ("3", 3),
                    ("5", 5),
                    ("7", 7),
                    ("10", 10),
                    ("15", 15),
                    ("30", 30),
                    ("60", 60),
                ],
                daemon.time_signal_before,
                |settings, value| settings.time_signal_before = value,
                (narrow, theme),
                cx,
            ));
            rows.push(choice_row_of(
                "Seconds after",
                ("How long the new time stays", 1),
                [
                    ("1", 1),
                    ("2", 2),
                    ("3", 3),
                    ("5", 5),
                    ("10", 10),
                    ("30", 30),
                    ("60", 60),
                ],
                daemon.time_signal_after,
                |settings, value| settings.time_signal_after = value,
                (narrow, theme),
                cx,
            ));
            rows.push(choice_row(
                "Change of the digits",
                "As on the clock",
                [
                    ("Flip", DigitAnimation::Flip),
                    ("Roll up", DigitAnimation::RollUp),
                    ("Roll down", DigitAnimation::RollDown),
                    ("Fade", DigitAnimation::Fade),
                    ("None", DigitAnimation::None),
                ],
                daemon.time_signal_animation,
                |settings, value| settings.time_signal_animation = value,
                (narrow, theme),
                cx,
            ));
        }
        let show = keyboard(button("Show it now", theme), theme)
            .on_click(cx.listener(|this, _, _, _| this.link.send(Call::ShowTime)));
        rows.push(
            setting(
                "Try it",
                "On all decks, with at most 3 seconds before the change",
                theme,
            )
            .child(show)
            .into_any_element(),
        );
        settings_panel(rows, theme).into_any_element()
    }

    pub(super) fn deck_id(&self) -> Option<String> {
        let deck = self.status.as_ref()?.deck.as_ref()?;
        Some(deck.id.clone())
    }

    fn set_deck_font(&mut self, font: Option<String>, cx: &mut Context<Self>) {
        let Some(id) = self.deck_id() else {
            return;
        };
        self.change_daemon(
            |settings| {
                let mut deck = settings.decks.remove(&id).unwrap_or_default();
                deck.font = font;
                // Only decks with settings of their own are kept.
                if deck != DeckSettings::default() {
                    settings.decks.insert(id, deck);
                }
            },
            cx,
        );
    }

    fn fonts(&self, daemon: &DaemonSettings, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let font = daemon.font.clone();
        let back = reset_slot(
            "reset font of all",
            font.is_some().then(|| "Automatic".into()),
            theme,
            cx.listener(|this, _, _, cx| this.change_daemon(|settings| settings.font = None, cx)),
        );
        let choose = font_button("font of all", font, theme, cx, |this, font, cx| {
            this.change_daemon(|settings| settings.font = font, cx);
        });
        let mut rows = vec![
            setting(
                "Font",
                "For the text on all decks. An item can have its own.",
                theme,
            )
            .child(with_reset(choose, back, false))
            .into_any_element(),
        ];
        if let Some(id) = self.deck_id() {
            let font = daemon.decks.get(&id).and_then(|deck| deck.font.clone());
            let back = reset_slot(
                "reset font of deck",
                font.is_some().then(|| "Automatic".into()),
                theme,
                cx.listener(|this, _, _, cx| this.set_deck_font(None, cx)),
            );
            let choose = font_button("font of deck", font, theme, cx, Self::set_deck_font);
            rows.push(
                setting("Font of this deck", "Instead of the one above", theme)
                    .child(with_reset(choose, back, false))
                    .into_any_element(),
            );
        }
        settings_panel(rows, theme).into_any_element()
    }

    fn units(
        &self,
        daemon: &DaemonSettings,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let units = daemon.units;
        let here = Units::default().resolve();
        let temperature = match here.temperature {
            Temperature::Fahrenheit => "In your region: °F",
            _ => "In your region: °C",
        };
        let distance = match here.distance {
            Distance::Miles => "In your region: miles",
            _ => "In your region: km",
        };
        let wind = match here.wind {
            Wind::Mph => "In your region: mph",
            _ => "In your region: km/h",
        };
        let rain = match here.rain {
            Rain::Inch => "In your region: inches",
            _ => "In your region: mm",
        };
        let rows = vec![
            choice_row(
                "Temperature",
                temperature,
                [
                    ("Region", Temperature::System),
                    ("°C", Temperature::Celsius),
                    ("°F", Temperature::Fahrenheit),
                ],
                units.temperature,
                |settings, value| settings.units.temperature = value,
                (narrow, theme),
                cx,
            ),
            choice_row(
                "Distance",
                distance,
                [
                    ("Region", Distance::System),
                    ("km", Distance::Km),
                    ("miles", Distance::Miles),
                ],
                units.distance,
                |settings, value| settings.units.distance = value,
                (narrow, theme),
                cx,
            ),
            choice_row(
                "Wind",
                wind,
                [
                    ("Region", Wind::System),
                    ("km/h", Wind::Kmh),
                    ("mph", Wind::Mph),
                    ("m/s", Wind::Ms),
                    ("knots", Wind::Knots),
                ],
                units.wind,
                |settings, value| settings.units.wind = value,
                (narrow, theme),
                cx,
            ),
            choice_row(
                "Rain",
                rain,
                [
                    ("Region", Rain::System),
                    ("mm", Rain::Mm),
                    ("inches", Rain::Inch),
                ],
                units.rain,
                |settings, value| settings.units.rain = value,
                (narrow, theme),
                cx,
            ),
            choice_row(
                "Memory and data",
                "GB counts in steps of 1000, GiB in steps of 1024",
                [("GiB", Data::System), ("GB", Data::Gb)],
                // GiB without a choice, so both mean the same.
                match units.data {
                    Data::Gib => Data::System,
                    data => data,
                },
                |settings, value| settings.units.data = value,
                (narrow, theme),
                cx,
            ),
        ];
        settings_panel(rows, theme).into_any_element()
    }

    fn brightness_row(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let value = self.brightness.unwrap_or(0);
        let part = f32::from(value) / 100.;
        let bounds = self.brightness_bounds.clone();
        let rail = div()
            .debug_selector(|| "brightness".into())
            .relative()
            .h_full()
            .flex()
            .items_center()
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.))
                    .bg(theme.track)
                    .child(div().h_full().w(relative(part)).bg(theme.accent)),
            )
            .child(
                // The space around the handle cuts it out of the track.
                div()
                    .absolute()
                    .left(relative(part))
                    .ml(px(-8.))
                    .px(px(3.))
                    .bg(theme.raised)
                    .child(div().w(px(10.)).h(px(16.)).rounded(px(1.)).bg(theme.text)),
            );
        let control = div()
            .id("brightness slider")
            .w(px(240.))
            .h(px(30.))
            // Room for half of the handle on both ends.
            .px(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme.raised)
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|control| control.border_color(theme.text))
            .child(rail)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.brightness_held = true;
                    this.drag_brightness(event.position, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let value = match event.keystroke.key.as_str() {
                    "left" => value.saturating_sub(5),
                    "right" => (value + 5).min(100),
                    _ => return,
                };
                this.set_brightness(value, cx);
                cx.stop_propagation();
            }));
        let control = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(control)
            // As wide as the longest value, so nothing moves.
            .child(
                mono(format!("{value} %"))
                    .w(px(52.))
                    .flex_none()
                    .text_right(),
            );
        setting("Brightness", "Of the keys and the touch strip", theme)
            .child(control)
            .into_any_element()
    }
}

impl Editor {
    fn about(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let logo = usrdeck_logo(theme);
        let head = div()
        .p(px(24.))
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(img(Arc::clone(logo)).h(px(40.)).w(px(204.)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(mono(format!("Version {}", version(env!("CARGO_PKG_VERSION")))).font_weight(FontWeight::BOLD))
                .child(
                    div()
                        .text_color(theme.muted)
                        .line_height(px(20.))
                        .child("For stream controllers on Linux and Windows. usrdeck is part of usrutils, together with usrfm, vetctl and odfs."),
                ),
        );
        let last = LINKS.len() - 1;
        let links = LINKS.iter().enumerate().map(|(ix, (name, text, url))| {
            let row = setting_row()
                .id(*name)
                // The highlight has the corners of the card.
                .when(ix == 0, |row| row.rounded_t(px(12.)))
                .when(ix == last, |row| row.rounded_b(px(12.)))
                .cursor_pointer()
                .hover(|row| row.bg(theme.hover))
                .child(setting_label(*name, *text, theme.muted))
                // An arrow that leaves its box.
                .child(window_glyph("M3 9L9 3M4.5 3H9V7.5", theme.muted))
                .on_click(move |_, _, cx| cx.open_url(url));
            keyboard(row, theme).into_any_element()
        });
        let mut facts = crash::facts();
        facts.extend(window_facts(theme, window));
        let text = crash::as_text(&facts);
        let copy =
            keyboard(button("Copy", theme), theme).on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                this.tell("Copied.", false, cx);
            }));
        let count = crash::reports().len();
        let note = match count {
            0 => "None yet. When a part of usrdeck crashes, it writes one here and sends nothing."
                .into(),
            1 => "1 report on this computer. usrdeck sends nothing.".into(),
            _ => format!("{count} reports on this computer. usrdeck sends nothing."),
        };
        let open = action_button("Open folder", false, count > 0, theme)
            .when(count > 0, |button| {
                button.on_click(|_, _, cx| cx.open_with_system(&crash::folder()))
            });
        let mut help = vec![
            setting("This computer", "Helps when you report a problem", theme)
                .child(copy)
                .into_any_element(),
            div()
                .p(px(16.))
                .child(facts_list(facts, theme))
                .into_any_element(),
            setting("Crash reports", note, theme)
                .child(open)
                .into_any_element(),
        ];
        if let Some(file) = licenses_of_others() {
            let open = action_button("Open file", false, true, theme)
                .on_click(move |_, _, cx| cx.open_with_system(&file));
            let row = setting("Parts from others", "Their names and licenses", theme);
            help.push(row.child(open).into_any_element());
        }
        let trademark = "Works with devices from Elgato. usrdeck does not come from Elgato and is not \
        connected to it. Elgato and Stream Deck are trademarks of Corsair Memory, Inc.";
        vec![
            settings_panel(vec![head.into_any_element()], theme).into_any_element(),
            settings_panel(links.collect(), theme).into_any_element(),
            settings_panel(help, theme).into_any_element(),
            div()
                .px(px(16.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(theme.muted)
                .child(trademark)
                .into_any_element(),
        ]
    }

    /// So a crash report can tell it, when nobody can be asked any more.
    pub(super) fn tell_crashes(&mut self, theme: Theme, window: &Window) {
        let now = Some((window.viewport_size(), theme.dark));
        if self.told_window != now {
            self.told_window = now;
            crash::remember(&window_facts(theme, window));
        }
    }
}
