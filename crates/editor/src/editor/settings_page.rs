// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Settings of the editor and the deck. They are saved as soon as they change.

use std::sync::LazyLock;

use gpui::{
    AnyElement, Div, FontWeight, Image, ImageFormat, KeyDownEvent, MouseButton, MouseDownEvent,
    Stateful, canvas, div, img, relative,
};
use usrdeck_core::ipc::PluginKind;
use usrdeck_core::version::version;

use super::view::panel;
use super::*;
use crate::icon::Icon;
use crate::settings::{Logo, ThemeChoice};
use crate::theme::{MONO, Theme};
use crate::widgets::{
    action_button, button, keyboard, mono, segment, segments, setting, setting_label, setting_row,
    settings_panel, switch, wide_setting, window_glyph,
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

impl Category {
    const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Deck,
        Self::Plugins,
        Self::Shortcuts,
        Self::About,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Deck => "Deck",
            Self::Plugins => "Plugins",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Palette,
            Self::Deck => Icon::SquaresFour,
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
        self.settings_open = match self.settings_open {
            Some(_) => None,
            None => Some(Category::Appearance),
        };
        self.look_at_autostart(cx);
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

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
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
    fn change_daemon(&mut self, change: impl FnOnce(&mut DaemonSettings), cx: &mut Context<Self>) {
        let Some(settings) = &mut self.daemon else {
            return;
        };
        let before = settings.clone();
        change(settings);
        if *settings != before {
            self.link.send(Call::SaveSettings(settings.clone()));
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
            Category::Deck => self.deck_settings(theme, cx),
            Category::Plugins => self.plugin_list(theme, cx),
            Category::Shortcuts => vec![shortcuts(theme)],
            Category::About => about(theme),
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
        let items = Category::ALL.map(|category| {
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
                    this.settings_open = Some(category);
                    cx.notify();
                }));
            keyboard(item, theme)
        });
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
            wide_setting(
                "Theme",
                "System follows your desktop",
                choice,
                narrow,
                theme,
            )
            .into_any_element(),
            wide_setting("Logo", "At the top left of the window", logo, narrow, theme)
                .into_any_element(),
            wide_setting(
                "Accent color",
                "For what is selected or active",
                self.accents(theme, cx),
                narrow,
                theme,
            )
            .into_any_element(),
        ];
        vec![settings_panel(rows, theme).into_any_element()]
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

    fn deck_settings(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let follows = self.settings.select_on_press;
        let follow = keyboard(switch("select on press", follows, theme), theme).on_click(
            cx.listener(move |this, _, _, cx| {
                this.change_settings(|settings| settings.select_on_press = !follows, cx);
            }),
        );
        let starts = self.autostart.unwrap_or_default();
        let start = keyboard(switch("autostart", starts, theme), theme)
            .on_click(cx.listener(move |this, _, _, cx| this.set_autostart(!starts, cx)));
        let rows = vec![
            self.brightness_row(theme, cx),
            setting(
                "Select on press",
                "A press on the deck selects that key, dial or widget here",
                theme,
            )
            .child(follow)
            .into_any_element(),
            setting(
                "Start with the session",
                "The deck works after you log in, without this window",
                theme,
            )
            .child(start)
            .into_any_element(),
        ];
        let facts = self.status.as_ref().map(|status| {
            let mut facts = vec![("Daemon", format!("usrdeckd {}", version(&status.version)))];
            if let Some(deck) = &status.deck {
                facts.push(("Deck", deck.name.clone()));
                facts.push(("Serial number", deck.id.clone()));
            }
            let rows = facts.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .gap(px(16.))
                    .line_height(px(22.))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_none()
                            .text_color(theme.muted)
                            .child(name),
                    )
                    .child(mono(value).flex_1().min_w_0())
            });
            let rows = div().p(px(16.)).flex().flex_col().children(rows);
            settings_panel(vec![rows.into_any_element()], theme).into_any_element()
        });
        let mut parts = vec![settings_panel(rows, theme).into_any_element()];
        parts.extend(facts);
        parts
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

    fn plugin_list(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let folder = usrdeck_core::paths::data().join("plugins");
        let shown = folder.display().to_string();
        let open = keyboard(button("Open folder", theme), theme).on_click(cx.listener(
            move |this, _, _, cx| match std::fs::create_dir_all(&folder) {
                Ok(()) => cx.open_with_system(&folder),
                Err(error) => {
                    let text = format!("Cannot create {}: {error}", folder.display());
                    this.tell_problem(text, cx);
                }
            },
        ));
        let is_online = self.connection == Connection::Online;
        let reload = action_button("Reload", false, is_online, theme).when(is_online, |button| {
            button.on_click(cx.listener(|this, _, _, _| {
                this.link.send(Call::ReloadPlugins);
                this.link.send(Call::Plugins);
                this.link.send(Call::Actions);
            }))
        });
        let head = setting("Plugin folder", shown, theme).child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(reload)
                .child(open),
        );
        let plugins = self.plugins.iter().map(|plugin| {
            let kind = match plugin.kind {
                PluginKind::Native => "usrdeck plugin",
                PluginKind::Elgato => "Stream Deck plugin",
                PluginKind::Web => "HTML widgets",
            };
            let author = if plugin.author.is_empty() {
                kind.to_string()
            } else {
                format!("{kind} by {}", plugin.author)
            };
            let (state, color) = match (&plugin.problem, plugin.running) {
                (Some(_), _) => ("Problem", theme.danger),
                (None, true) => ("Running", theme.accent),
                (None, false) => ("Not running", theme.track),
            };
            setting_row()
                .debug_selector(|| format!("plugin {}", plugin.id))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .line_height(relative(1.35))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(SharedString::from(plugin.name.clone()))
                                .child(
                                    mono(plugin.version.clone())
                                        .text_size(px(12.))
                                        .text_color(theme.muted),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.muted)
                                .child(author),
                        )
                        .children(plugin.problem.clone().map(|problem| {
                            div()
                                .text_size(px(12.))
                                .text_color(theme.danger)
                                .child(problem)
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(div().size(px(8.)).bg(color))
                        .child(state),
                )
                .into_any_element()
        });
        let mut plugins: Vec<_> = plugins.collect();
        if plugins.is_empty() {
            let text = if is_online {
                "No plugins are installed. The built-in actions work without any."
            } else {
                "The list comes from usrdeckd, which is not running."
            };
            plugins.push(
                setting_row()
                    .text_color(theme.muted)
                    .child(text)
                    .into_any_element(),
            );
        }
        vec![
            settings_panel(vec![head.into_any_element()], theme).into_any_element(),
            settings_panel(plugins, theme).into_any_element(),
        ]
    }
}

fn shortcuts(theme: Theme) -> AnyElement {
    let rows = HELP.iter().map(|(name, keys)| {
        setting_row()
            .min_h(px(42.))
            .py(px(6.))
            .child(div().flex_1().min_w_0().child(*name))
            .child(
                mono(*keys)
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(theme.muted),
            )
            .into_any_element()
    });
    settings_panel(rows.collect(), theme).into_any_element()
}

fn about(theme: Theme) -> Vec<AnyElement> {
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
                        .child("For stream controllers on Linux. usrdeck is part of usrutils, together with usrfm, vetctl and odfs."),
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
            .child(setting_label(name, *text, theme.muted))
            // An arrow that leaves its box.
            .child(window_glyph("M3 9L9 3M4.5 3H9V7.5", theme.muted))
            .on_click(move |_, _, cx| cx.open_url(url));
        keyboard(row, theme).into_any_element()
    });
    let trademark = "Works with devices from Elgato. usrdeck does not come from Elgato and is not \
        connected to it. Elgato and Stream Deck are trademarks of Corsair Memory, Inc.";
    vec![
        settings_panel(vec![head.into_any_element()], theme).into_any_element(),
        settings_panel(links.collect(), theme).into_any_element(),
        div()
            .px(px(16.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(theme.muted)
            .child(trademark)
            .into_any_element(),
    ]
}
