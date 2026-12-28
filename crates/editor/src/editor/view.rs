// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The title bar with profile and pages, and how the parts of the window are arranged.

use gpui::{
    AnimationExt, AnyElement, ClickEvent, Div, ExternalPaths, FontWeight, MouseButton,
    MouseDownEvent, Stateful, div, img,
};

use super::deck::Scale;
use super::inspector::tool;
use super::settings_page::usrdeck_logo;
use super::which::Goes;
use super::*;
use crate::frame::{frame, rounding, window_buttons};
use crate::icon::Icon;
use crate::motion::spring;
use crate::settings::Logo;
use crate::system::{group_on_title_bar, on_title_bar, title_bar};
use crate::theme::{MONO, SANS, Theme};
use crate::widgets::{action_button, button, heading, keyboard, press_stays, tip, window_glyph};

const TITLE_BAR: f32 = 52.;
const LOGO_HEIGHT: f32 = 26.;
const LOGO_WIDTH: f32 = 132.6;
/// Ends between the u and the s.
const SHORT_LOGO_WIDTH: f32 = 42.9;
const CROSS: &str = "M1.5 1.5L10.5 10.5M10.5 1.5L1.5 10.5";
/// The settings of an item need at least this much below the deck.
const INSPECTOR: f32 = 262.;
/// Around the panel, together with the shadow of the window.
const MARGIN: f32 = 8.;
/// Below this width the title bar has no room for the name of the deck.
const NARROW: f32 = 960.;

struct DraggedPage {
    id: String,
    name: SharedString,
    at: Point<Pixels>,
}

/// The name of a page on the way to its new place.
struct PageGhost {
    name: SharedString,
    at: Point<Pixels>,
}

impl Render for PageGhost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        div().pl(self.at.x).pt(self.at.y).child(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(theme.raised)
                .border_1()
                .border_color(theme.border)
                .text_color(theme.text)
                .font_family(SANS)
                .text_size(px(13.))
                .child(self.name.clone()),
        )
    }
}

impl crate::pack::HasIcons for Editor {
    fn icons(&mut self) -> &mut Icons {
        &mut self.icons
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        if !cx.has_active_drag() {
            self.hint = None;
        }
        self.tell_crashes(theme, window);
        self.focus_soundboard(window, cx);
        self.keep_focus_on_question(window, cx);
        let shadow = if rounding(window) > px(0.) { 26. } else { 0. };
        let size = window.viewport_size();
        let width = f32::from(size.width) - shadow - actions_list::WIDTH - MARGIN;
        let height = f32::from(size.height) - shadow - TITLE_BAR - MARGIN;
        let body = if let Some(open) = self.settings_open {
            self.settings_page(open, theme, window, cx)
        } else if let Some(open) = &self.soundboard {
            self.soundboard_page(open, theme, window, cx)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    panel(theme)
                        .ml(px(MARGIN))
                        .child(self.deck_page(width, height, theme, window, cx)),
                )
                .child(self.actions_list(theme, window, cx))
                .into_any_element()
        };
        let content = div()
            .key_context("Editor")
            .track_focus(&self.focus)
            .relative()
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::find_action))
            .on_action(cx.listener(Self::quick_search))
            .on_action(cx.listener(Self::select_none))
            .on_action(cx.listener(Self::close_window))
            .on_action(cx.listener(|this, _: &NewPage, _, cx| this.new_page(cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.step_page(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.step_page(-1, cx)))
            .on_action(cx.listener(|this, _: &RenamePage, window, cx| {
                let (_, page) = this.open_ids();
                this.rename(Renaming::Page(page), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            .child(self.mouse_watch(cx))
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.mouse_up(cx)),
            )
            // Keys and the strip take what is for them before.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.install_dropped(paths, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .rounded(rounding(window))
            .bg(theme.frame)
            .text_color(theme.text)
            .font_family(SANS)
            .text_size(px(13.))
            .child(self.title_bar(theme, window, cx))
            .child(body)
            .children(self.notice(theme, cx))
            .children(self.menu.clone())
            .children(self.icon_picker.clone())
            .children(self.color_picker.clone())
            .children(self.quick.clone())
            .children(self.finder.clone())
            .children(self.install_modal(theme, window, cx));
        frame(content, theme, window)
    }
}

/// The page, one step above the frame.
pub(super) fn panel(theme: Theme) -> Div {
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .mb(px(MARGIN))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(12.))
        .bg(theme.panel)
        .border_1()
        .border_color(theme.border)
}

impl Editor {
    fn deck_page(
        &self,
        width: f32,
        height: f32,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().flex_1().min_h_0().flex().flex_col();
        if self.document.page().is_none() {
            return page.child(self.nothing_to_show(theme, cx));
        }
        let status = self.status_line(theme, cx);
        let taken = if status.is_some() { 44. } else { 0. };
        let room = (height - INSPECTOR - 40. - taken).max(180.);
        let scale = Scale::fitting(self.shape, width - 48., room);
        // In the middle, but on whole pixels, or thin lines would blur.
        let left = ((width - scale.width(self.shape)) / 2.).floor();
        page.children(status)
            .child(
                div()
                    .id("around the deck")
                    .debug_selector(|| "around the deck".into())
                    .on_click(cx.listener(|this, _, window, cx| this.click_nothing(window, cx)))
                    .flex_none()
                    .py(px(20.))
                    .pl(px(left.max(0.)))
                    .flex()
                    .child(self.deck(scale, theme, cx)),
            )
            .child(div().h(px(1.)).flex_none().bg(theme.border))
            .child(self.inspector(width, theme, window, cx))
    }

    /// Why the deck does not show what is here. Nothing when it does.
    fn status_line(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let (text, can_retry) = match (&self.connection, &self.status) {
            (Connection::Offline(reason), _) => (
                format!("{reason} Changes are kept until it runs again."),
                true,
            ),
            (_, Some(status)) if status.problem.is_some() => {
                let problem = status.problem.as_deref().unwrap_or_default();
                let text = format!("{problem} You can build your pages here in the meantime.");
                (text, false)
            }
            (_, Some(status)) if status.standby => ("The deck is in standby.".into(), false),
            _ => return None,
        };
        let rests = matches!(self.connection, Connection::Online)
            && self.status.as_ref().is_some_and(|s| s.problem.is_none());
        let line = div()
            .debug_selector(|| "status line".into())
            .flex_none()
            .min_h(px(44.))
            .px(px(24.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(theme.border)
            .child(match rests {
                true => Icon::Info.draw(16., theme.muted),
                false => Icon::Warning.draw(16., theme.danger),
            })
            .child(div().flex_1().min_w_0().line_height(px(18.)).child(text))
            .when(can_retry, |line| {
                line.child(
                    keyboard(button("Try again", theme).h(px(28.)), theme)
                        .on_click(cx.listener(|this, _, _, _| this.link.try_now())),
                )
            })
            .when(rests, |line| {
                line.child(
                    keyboard(button("Wake", theme).h(px(28.)), theme)
                        .on_click(cx.listener(|this, _, _, _| this.turn_standby(false))),
                )
            });
        Some(line)
    }

    fn nothing_to_show(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Connection::Offline(reason) = &self.connection else {
            // It takes only a moment, and a text that flashes would be worse than none.
            return div().into_any_element();
        };
        div()
            .debug_selector(|| "offline".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(heading(reason.clone()))
            .child(
                div()
                    .max_w(px(420.))
                    .text_center()
                    .line_height(px(20.))
                    .text_color(theme.muted)
                    .child("usrdeckd runs the deck and keeps the profiles. Without it there is nothing to edit."),
            )
            .child(
                action_button("Try again", true, true, theme)
                    .on_click(cx.listener(|this, _, _, _| this.link.try_now())),
            )
            .into_any_element()
    }

    // Title bar

    fn title_bar(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // The names of the pages are more important than that of the deck.
        let narrow = f32::from(window.viewport_size().width) < NARROW;
        div()
            .id("title bar")
            .h(px(TITLE_BAR))
            .flex_none()
            .pl(px(14.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(2.))
            .map(|bar| title_bar(bar, cx.listener(|this, _, _, _| this.moving = true)))
            .child(self.logo(narrow, theme))
            .children(self.profile_button(theme, cx))
            .child(self.page_tabs(theme, cx))
            .child(self.deck_state(narrow, theme, cx))
            .child(
                self.bar_tool(
                    "undo",
                    Icon::ArrowCounterClockwise,
                    self.document.can_undo(),
                    theme,
                )
                .tooltip(tip(with_key("Undo", "undo")))
                .on_click(cx.listener(|this, _, window, cx| this.undo(&Undo, window, cx))),
            )
            .child(
                self.bar_tool(
                    "redo",
                    Icon::ArrowClockwise,
                    self.document.can_redo(),
                    theme,
                )
                .tooltip(tip(with_key("Redo", "redo")))
                .on_click(cx.listener(|this, _, window, cx| this.redo(&Redo, window, cx))),
            )
            .child(
                self.bar_tool("quick search", Icon::MagnifyingGlass, true, theme)
                    .tooltip(tip(with_key("Search everything", "search")))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.quick_search(&QuickSearch, window, cx);
                    })),
            )
            .child(
                self.bar_tool("settings", Icon::GearSix, true, theme)
                    .tooltip(tip("Settings"))
                    .when(self.settings_open.is_some(), |button| {
                        button.bg(theme.hover)
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx))),
            )
            .children(window_buttons(theme, window).map(|buttons| div().ml(px(14.)).child(buttons)))
    }

    fn logo(&self, narrow: bool, theme: Theme) -> impl IntoElement + use<> {
        let shown = match self.settings.logo {
            Logo::Full if !narrow => LOGO_WIDTH,
            Logo::None => 0.,
            _ => SHORT_LOGO_WIDTH,
        };
        let logo = img(Arc::clone(usrdeck_logo(theme)))
            .h(px(LOGO_HEIGHT))
            .w(px(LOGO_WIDTH))
            .flex_none();
        div()
            .debug_selector(|| "logo".into())
            .flex_none()
            .h(px(LOGO_HEIGHT))
            .overflow_hidden()
            .child(logo)
            .with_spring("logo", spring(shown), |corner, width| {
                let width = width.clamp(0., LOGO_WIDTH);
                let part = (width / SHORT_LOGO_WIDTH).min(1.);
                // The gaps around it go away with it.
                corner
                    .w(px(width))
                    .ml(px(part * 6.))
                    .mr(px(part * 12.))
                    .opacity(part)
            })
    }

    fn bar_tool(&self, id: &'static str, icon: Icon, enabled: bool, theme: Theme) -> Stateful<Div> {
        let color = if enabled { theme.text } else { theme.track };
        on_title_bar(
            div()
                .id(id)
                .debug_selector(|| id.into())
                .size(px(32.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(|button| button.bg(theme.hover))
                })
                .child(icon.draw(17., color)),
        )
    }

    fn name_field(
        input: &Entity<Input>,
        width: f32,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        on_title_bar(div().id("name field"))
            .debug_selector(|| "name field".into())
            .h(px(34.))
            .w(px(width))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.accent)
            .child(input.clone())
            // Most of the window does not take the focus away.
            .on_mouse_down_out(cx.listener(|this, _, _, _| this.leave_rename()))
    }

    fn profile_button(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let profile = self.document.profile()?;
        if let Some(Rename {
            what: Renaming::Profile,
            input,
            ..
        }) = &self.renaming
        {
            return Some(Self::name_field(input, 180., theme, cx).into_any_element());
        }
        let name = SharedString::from(profile.name.clone());
        let button = on_title_bar(div().id("profile"))
            .debug_selector(|| "profile".into())
            .h(px(34.))
            .max_w(px(220.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(9.))
            .bg(theme.frame)
            .cursor_pointer()
            .hover(|button| button.bg(theme.hover))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(14.))
                    .child(name),
            )
            .child(Icon::CaretDown.draw(11., theme.muted))
            .on_click(cx.listener(|this, _, window, cx| {
                let inset = window.client_inset().unwrap_or_default();
                let at = gpui::point(inset + px(14.), inset + px(TITLE_BAR - 6.));
                this.profile_menu(at, window, cx);
            }));
        Some(keyboard(button, theme).into_any_element())
    }

    /// Hears of every press and release first. On Windows the controls in the title bar hide what
    /// is behind them, so listeners of the window itself would miss those.
    fn mouse_watch(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let paint = move |_, _: (), window: &mut Window, _: &mut gpui::App| {
            let pressed = this.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    pressed.update(cx, |this, _| this.mouse_down());
                }
            });
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, window, cx| {
                if phase.capture() {
                    this.update(cx, |this, cx| this.mouse_released(window, cx));
                }
            });
        };
        gpui::canvas(|_, _, _| (), paint).absolute().size_0()
    }

    fn page_tabs(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let bar = div()
            .flex_1()
            .min_w_0()
            .ml(px(10.))
            .flex()
            .items_center()
            .gap(px(4.));
        let Some(profile) = self.document.profile() else {
            return bar;
        };
        let (_, open) = self.open_ids();
        let level = self.document.level();
        let count = level.len();
        let parent = profile
            .page(&open)
            .and_then(|page| profile.page(page.parent.as_ref()?));
        let is_folder = parent.is_some();
        let out = parent.map(|parent| {
            let id = parent.id.clone();
            let out = on_title_bar(div().id("out of the folder"))
                .debug_selector(|| "out of the folder".into())
                .h(px(34.))
                .max_w(px(160.))
                .flex_none()
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(9.))
                .bg(theme.frame)
                .text_color(theme.muted)
                .cursor_pointer()
                .hover(|out| out.bg(theme.raised).text_color(theme.text))
                .child(Icon::ArrowLeft.draw(14., theme.muted))
                .child(div().min_w_0().truncate().child(parent.name.clone()))
                .tooltip(tip("Out of this folder"))
                .on_click(cx.listener(move |this, _, _, cx| this.open_page(&id, cx)));
            keyboard(out, theme)
        });
        let pages = level.into_iter().enumerate();
        let tabs: Vec<_> = pages
            .map(|(ix, page)| {
                if let Some(Rename {
                    what: Renaming::Page(id),
                    input,
                    ..
                }) = &self.renaming
                    && *id == page.id
                {
                    return Self::name_field(input, 140., theme, cx).into_any_element();
                }
                self.page_tab(ix, page, page.id == open, count > 1, theme, cx)
                    .into_any_element()
            })
            .collect();
        let settings_open = self.settings_open.is_some();
        bar.children(out)
            .child(
                group_on_title_bar(div().id("pages"))
                    .min_w_0()
                    .flex()
                    .flex_shrink(1.)
                    .gap(px(4.))
                    .overflow_x_scroll()
                    .children(tabs),
            )
            // A folder is one page. More room is in another folder.
            .when(!settings_open && !is_folder, |bar| {
                bar.child(
                    self.bar_tool("new page", Icon::Plus, true, theme)
                        .tooltip(tip("New page"))
                        .on_click(cx.listener(|this, _, _, cx| this.new_page(cx))),
                )
            })
    }

    fn page_tab(
        &self,
        ix: usize,
        page: &Page,
        is_open: bool,
        can_close: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = page.id.clone();
        let name = SharedString::from(page.name.clone());
        let group = SharedString::from(format!("page {id}"));
        let (open_id, menu_id, close_id) = (id.clone(), id.clone(), id.clone());
        let middle_id = id.clone();
        let cross = div()
            .id("delete page")
            .debug_selector(|| format!("delete page {ix}"))
            .size(px(18.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .invisible()
            .group_hover(group.clone(), |cross| cross.visible())
            .hover(|cross| cross.bg(theme.track))
            .child(window_glyph(CROSS, theme.muted).size(px(8.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.close_page(&close_id, cx);
            }));
        let tab = press_stays(div().id(group.clone()))
            .group(group)
            .debug_selector(|| format!("page {ix}"))
            .h(px(34.))
            .min_w(px(72.))
            .max_w(px(180.))
            .flex_shrink(1.)
            .pl(px(12.))
            .pr(px(if can_close { 5. } else { 12. }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.))
            .rounded(px(9.))
            .cursor_pointer()
            .map(|tab| {
                if is_open {
                    tab.bg(theme.hover)
                } else {
                    tab.bg(theme.frame)
                        .text_color(theme.muted)
                        .hover(|tab| tab.bg(theme.raised).text_color(theme.text))
                }
            })
            .child(div().min_w_0().truncate().child(name.clone()))
            .when(can_close, |tab| tab.child(cross))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if event.click_count() == 2 {
                        return this.rename(Renaming::Page(open_id.clone()), window, cx);
                    }
                    this.open_page(&open_id, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_page(&middle_id, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.page_menu(menu_id.clone(), event.position, window, cx);
                }),
            )
            .on_drag(
                DraggedPage {
                    id,
                    name,
                    at: Point::default(),
                },
                |dragged, at, _, cx| {
                    let name = dragged.name.clone();
                    let at = at + dragged.at;
                    cx.new(|_| PageGhost { name, at })
                },
            )
            .drag_over::<DraggedPage>(move |style, _, _, _| style.bg(theme.selected))
            .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
                this.document.move_page(&dragged.id, ix);
                this.changed(cx);
            }));
        keyboard(tab, theme)
    }

    fn new_page(&mut self, cx: &mut Context<Self>) {
        self.settings_open = None;
        self.document.add_page();
        self.page_changed(cx);
    }

    /// Says how to get it back.
    pub(super) fn tell_deleted(&mut self, name: &str, cx: &mut Context<Self>) {
        let undo = first_key("undo").unwrap_or_else(|| "Undo".into());
        self.tell(format!("Deleted {name}. {undo} brings it back."), false, cx);
    }

    /// Without a question, because undo brings it back.
    fn close_page(&mut self, id: &str, cx: &mut Context<Self>) {
        let page = self.document.profile().and_then(|profile| {
            let page = profile.page(id)?;
            (profile.level(page).count() > 1).then(|| (page.name.clone(), page.items().count()))
        });
        let Some((name, items)) = page else { return };
        self.delete_page(id, cx);
        if items > 0 {
            self.tell_deleted(&name, cx);
        }
    }

    /// The name of the deck, or what is wrong in two words.
    fn deck_state(&self, narrow: bool, theme: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let status = self.status.as_ref();
        let deck = status.and_then(|status| status.deck.as_ref());
        let (text, color): (SharedString, _) = match (&self.connection, deck) {
            (Connection::Waiting, _) => ("Connecting".into(), theme.track),
            (Connection::Offline(_), _) => ("Not running".into(), theme.danger),
            (_, Some(deck)) if status.is_some_and(|status| status.problem.is_none()) => {
                (deck.name.clone().into(), theme.accent)
            }
            _ if status.is_some_and(|status| status.problem.is_some()) => {
                ("Deck not available".into(), theme.danger)
            }
            _ => ("No deck".into(), theme.muted),
        };
        let state = div()
            .id("deck state")
            .debug_selector(|| "deck state".into())
            .h(px(34.))
            .mx(px(4.))
            .px(px(8.))
            .rounded(px(9.))
            .bg(theme.frame)
            .cursor_pointer()
            .hover(|state| state.bg(theme.raised).text_color(theme.text))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(theme.muted)
            .child(div().size(px(8.)).flex_none().bg(color))
            .map(|state| {
                if narrow {
                    state.tooltip(tip(text))
                } else {
                    state.child(text)
                }
            })
            .child(Icon::CaretDown.draw(10., theme.muted))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                this.deck_menu(event.position(), window, cx);
            }));
        keyboard(on_title_bar(state), theme)
    }

    // Messages

    fn notice(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.notice.as_ref()?;
        let icon = if notice.is_problem {
            Icon::Warning.draw(16., theme.danger)
        } else {
            Icon::Check.draw(16., theme.accent)
        };
        let lines = notice
            .text
            .lines()
            .map(|line| div().child(line.to_string()));
        let lines: Vec<_> = lines.collect();
        let card = div()
            .id("notice")
            .debug_selector(|| "notice".into())
            .occlude()
            .max_w(px(560.))
            .pl(px(14.))
            .pr(px(6.))
            .py(px(6.))
            .flex()
            .items_start()
            .gap(px(10.))
            .rounded(px(10.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .child(div().pt(px(8.)).child(icon))
            .child(
                div()
                    .id("notice text")
                    .min_w_0()
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .py(px(7.))
                    .line_height(px(19.))
                    .children(lines),
            )
            .children(notice.file.clone().map(|file| {
                keyboard(button("Open folder", theme), theme)
                    .flex_none()
                    .on_click(move |_, _, cx| cx.reveal_path(&file))
            }))
            .children(notice.adds.clone().map(|adds| {
                keyboard(button("Add to the deck", theme), theme)
                    .flex_none()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.add_installed(&adds, window, cx);
                    }))
            }))
            .child(
                tool("close notice", Icon::X, theme)
                    .bg(theme.raised)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    })),
            );
        Some(
            div()
                .absolute()
                .bottom(px(24.))
                .left_0()
                .right(px(actions_list::WIDTH))
                .px(px(24.))
                .flex()
                .justify_center()
                .child(crate::motion::drop_in(card, -6., "notice in"))
                .into_any_element(),
        )
    }

    // Quick search

    pub(super) fn quick_search(
        &mut self,
        _: &QuickSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::quick::{Goal, Quick};
        if self.install.is_some() {
            return;
        }
        self.close_popups(window, cx);
        let mut goals: Vec<Goal> = Vec::new();
        for profile in self.document.profiles() {
            for page in &profile.pages {
                goals.push(Goal::Page {
                    profile: profile.id.clone(),
                    page: page.id.clone(),
                    name: page.name.clone(),
                    of: profile.name.clone(),
                });
            }
            goals.push(Goal::Profile {
                id: profile.id.clone(),
                name: profile.name.clone(),
            });
        }
        goals.push(Goal::Settings);
        let actions = self.actions.iter().map(|info| Goal::Action {
            icon: self.icons.get(&info.icon),
            info: Rc::new(info.clone()),
        });
        goals.extend(actions);
        let quick = cx.new(|cx| Quick::new(goals, "Actions, pages and profiles", window, cx));
        self.popup = vec![cx.subscribe_in(
            &quick,
            window,
            |this, _, goal: &Option<Goal>, window, cx| {
                this.close_popups(window, cx);
                match goal {
                    Some(Goal::Page { profile, page, .. }) => this.open(profile, Some(page), cx),
                    Some(Goal::Profile { id, .. }) => this.open(id, None, cx),
                    Some(Goal::Settings) => this.open_settings(Category::Appearance, cx),
                    Some(Goal::Action { info, .. }) => {
                        this.settings_open = None;
                        let at = this.place_of_menu();
                        this.add_and_ask(info, Goes::Spot(None), at, window, cx);
                    }
                    Some(Goal::Font(_) | Goal::Program(_)) | None => {}
                }
                cx.notify();
            },
        )];
        self.quick = Some(quick);
        cx.notify();
    }
}
