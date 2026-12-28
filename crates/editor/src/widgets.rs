// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Small parts that several pages use.

use gpui::{
    AnimationExt, AnyElement, AnyView, App, BoxShadow, ClickEvent, Context, Div, ElementId,
    FontWeight, MouseButton, Rgba, SharedString, Stateful, Transformation, Window, div, percentage,
    prelude::*, px, relative, transparent_black,
};

use usrdeck_core::action::Place;

use crate::icon::Icon;
use crate::motion::{fade_in, mix, spring};
use crate::theme::{MONO, SANS, Theme};

/// A line of text that appears when the mouse rests on something.
struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // It would cover the first entries of the menu that the button opened.
        if crate::menu::is_open() {
            return div().into_any_element();
        }
        let theme = Theme::of(window);
        let tip = div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(7.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .text_color(theme.text)
            .font_family(SANS)
            .text_size(px(12.))
            .child(self.0.clone());
        fade_in(tip, "tip").into_any_element()
    }
}

/// For `.tooltip(…)`.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// The small arrow of something that can be opened: to the right, or down when open.
pub fn chevron(id: impl Into<ElementId>, open: bool, size: f32, color: Rgba) -> impl IntoElement {
    let arrow = window_glyph("M4.5 2.5L8 6L4.5 9.5", color)
        .size(px(size))
        .flex_none();
    arrow.with_spring(id, spring(if open { 1. } else { 0. }), |arrow, part| {
        arrow.with_transformation(Transformation::rotate(percentage(part * 0.25)))
    })
}

pub fn mono(text: impl Into<SharedString>) -> Div {
    div().font_family(MONO).child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(MONO)
        .font_weight(FontWeight::BOLD)
        .text_size(px(15.))
        .child(text.into())
}

pub fn button(name: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    let name = name.into();
    div()
        .debug_selector(|| format!("button {name}"))
        .id(name.clone())
        .h(px(32.))
        .px(px(14.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(theme.hover)
        .cursor_pointer()
        .hover(|button| button.bg(theme.track))
        .child(name)
}

pub fn switch(id: impl Into<SharedString>, on: bool, theme: Theme) -> Stateful<Div> {
    let id = id.into();
    let part = if on { 1. } else { 0. };
    let fill = div().absolute().inset_0().rounded(px(11.)).bg(theme.accent);
    let knob = div().absolute().top(px(3.)).size(px(16.)).rounded_full();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .relative()
        .w(px(40.))
        .h(px(22.))
        .flex_none()
        .rounded(px(11.))
        .cursor_pointer()
        .bg(theme.track)
        .child(fill.with_spring("fill", spring(part), |fill, part| {
            fill.opacity(part.clamp(0., 1.))
        }))
        .child(knob.with_spring("knob", spring(part), move |knob, part| {
            knob.left(px(3. + 18. * part))
                .bg(mix(theme.text, theme.panel, part))
        }))
}

/// What is around the control does not hear of a press on it.
pub fn press_stays(control: Stateful<Div>) -> Stateful<Div> {
    control.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Three small shapes that no icon pack has in the same style.
pub fn window_glyph(path: &str, color: Rgba) -> gpui::Svg {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="{path}" fill="none" stroke="#000" stroke-width="1.5"/></svg>"##
    );
    gpui::svg()
        .data(svg.as_bytes())
        .size(px(12.))
        .text_color(color)
}

/// A button that brings the default back. Its place stays free, so nothing jumps.
pub fn reset_slot(
    id: impl Into<SharedString>,
    goal: Option<String>,
    theme: Theme,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let is_shown = goal.is_some();
    let button = div()
        .when(is_shown, |button| button.debug_selector(|| id.to_string()))
        .id(id)
        .size(px(26.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        // It lies on different backgrounds, so no ring as in `keyboard`.
        .border_1()
        .border_color(transparent_black())
        // After a click it holds the focus, and the keyboard has to go on from there.
        .tab_index(0)
        .tab_stop(is_shown);
    let Some(goal) = goal else {
        return button;
    };
    button
        .cursor_pointer()
        .hover(|button| button.bg(theme.hover))
        .focus_visible(|button| button.border_color(theme.text))
        .child(Icon::ArrowUUpLeft.draw(14., theme.muted))
        .tooltip(tip(format!("Reset to {goal}")))
        .on_click(run)
}

/// Where an action fits, as the shapes of the deck. What is missing leaves its place free, so
/// the columns line up.
pub fn place_icons(places: &[Place], color: Rgba) -> Div {
    let all = [
        (Place::Key, Icon::SquaresFour),
        (Place::Strip, Icon::Rectangle),
        (Place::Dial, Icon::Circle),
    ];
    div()
        .flex()
        .flex_none()
        .gap(px(5.))
        .children(all.map(|(place, icon)| {
            let fits = places.contains(&place);
            div()
                .size(px(12.))
                .children(fits.then(|| icon.draw(12., color)))
        }))
}

pub fn places_in_words(places: &[Place]) -> &'static str {
    let has = |place| places.contains(&place);
    match (has(Place::Key), has(Place::Strip), has(Place::Dial)) {
        (true, true, true) => "Keys and touch strip, works with dials",
        (true, true, false) => "Keys and touch strip",
        (true, false, true) => "Keys and dials",
        (true, false, false) => "Keys",
        (false, true, true) => "Touch strip, works with dials",
        (false, true, false) => "Touch strip",
        (false, false, true) => "Dials",
        (false, false, false) => "",
    }
}

/// A button that can be the main one of its page, and can be off.
pub fn action_button(
    name: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
    theme: Theme,
) -> Stateful<Div> {
    let name: SharedString = name.into();
    let (fill, hover, text) = match (enabled, primary) {
        (true, true) => (theme.accent, theme.accent.alpha(0.85), theme.panel),
        (true, false) => (theme.hover, theme.track, theme.text),
        (false, _) => (theme.raised, theme.raised, theme.muted.alpha(0.55)),
    };
    div()
        .id(name.clone())
        .debug_selector(|| format!("button {name}"))
        .h(px(32.))
        .min_w(px(76.))
        .px(px(14.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(fill)
        .text_color(text)
        .when(primary, |button| button.font_weight(FontWeight::BOLD))
        .when(enabled, |button| {
            keyboard(button, theme)
                .cursor_pointer()
                .hover(|button| button.bg(hover))
        })
        .child(name)
}

/// Makes a control reachable with Tab. It needs a background, the ring is drawn below it.
pub fn keyboard(control: Stateful<Div>, theme: Theme) -> Stateful<Div> {
    let ring = BoxShadow::new(px(0.), px(0.), theme.text.into()).spread_radius(px(2.));
    control
        .tab_index(0)
        .focus_visible(|control| control.shadow(vec![ring]))
}

/// Settings that belong together, with a line between the rows.
pub fn settings_panel(rows: Vec<AnyElement>, theme: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .rounded(px(12.))
        .bg(theme.raised)
        .children(rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .when(ix > 0, |row| row.border_t_1().border_color(theme.border))
                .child(row)
        }))
}

/// The name of a setting and a short note. Add the control as a child.
pub fn setting(title: impl Into<SharedString>, note: impl Into<SharedString>, theme: Theme) -> Div {
    setting_row().child(setting_label(title, note, theme.muted))
}

pub fn setting_row() -> Div {
    div()
        .min_h(px(56.))
        .px(px(16.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(24.))
}

pub fn setting_label(
    title: impl Into<SharedString>,
    note: impl Into<SharedString>,
    color: Rgba,
) -> Div {
    // An empty line below the title would look like something is missing.
    let note = Some(note.into()).filter(|note| !note.is_empty());
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .line_height(relative(1.35))
        .child(title.into())
        .children(note.map(|note| div().text_size(px(12.)).text_color(color).child(note)))
}

/// Like `setting`, but the control goes below the text when there is little room.
pub fn wide_setting(
    title: &'static str,
    note: impl Into<SharedString>,
    control: impl IntoElement,
    narrow: bool,
    theme: Theme,
) -> Div {
    let label = setting_label(title, note, theme.muted);
    if narrow {
        setting_row()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(label.flex_none().w_full())
            .child(control)
    } else {
        setting_row().child(label).child(control)
    }
}

/// Holds the `segment`s of one choice.
/// The name keeps choices with the same text in other rows apart. Sharing their state would lose
/// clicks.
pub fn segments(name: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    div()
        .id(name.into())
        .flex()
        .flex_none()
        .p(px(3.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(theme.panel)
        .border_1()
        .border_color(theme.border)
}

pub fn segment(name: impl Into<SharedString>, chosen: bool, theme: Theme) -> Stateful<Div> {
    let name = name.into();
    let fill = div()
        .absolute()
        .inset_0()
        .rounded(px(5.))
        .bg(theme.selected);
    let part = if chosen { 1. } else { 0. };
    let segment = div()
        .id(name.clone())
        .debug_selector(|| format!("choice {name}"))
        .relative()
        .h(px(26.))
        .px(px(12.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(5.))
        .bg(theme.panel)
        .cursor_pointer()
        .when(!chosen, |segment| {
            segment
                .text_color(theme.muted)
                .hover(|segment| segment.bg(theme.hover).text_color(theme.text))
        })
        .child(fill.with_spring("chosen", spring(part), |fill, part| {
            fill.opacity(part.clamp(0., 1.))
        }))
        .child(div().relative().child(name));
    keyboard(segment, theme)
}
