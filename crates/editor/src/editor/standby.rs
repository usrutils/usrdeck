// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What a deck does while nobody uses it, on the page of its settings.

use gpui::{AnyElement, Div, MouseButton, div};
use usrdeck_core::deck::DeckSettings;
use usrdeck_core::ipc::Status;
use usrdeck_core::standby::{LONGEST, MINUTES, NEVER, Standby, StandbyShows, clock_profile};

use super::inspector::drop_button;
use super::settings_page::with_reset;
use super::*;
use crate::menu::Item as Entry;
use crate::theme::{MONO, Theme};
use crate::widgets::{
    button, keyboard, reset_slot, segment, segments, setting, settings_panel, switch, wide_setting,
};

fn minutes_text(minutes: u16) -> String {
    match minutes {
        NEVER => String::new(),
        minutes => minutes.to_string(),
    }
}

const BRIGHTNESS: [u8; 5] = [5, 10, 15, 25, 50];

/// The fields for own numbers. They show the current value, also a common one.
pub(super) struct Numbers {
    minutes: Entity<Input>,
    brightness: Entity<Input>,
    /// What the fields were last set to.
    seen: Option<(u16, u8)>,
}

impl Numbers {
    pub(super) fn new(cx: &mut Context<Editor>) -> Self {
        let mut field = |minutes: bool| {
            let input = cx.new(|cx| Input::new("", "", cx).tab_stop());
            cx.observe(&input, move |this, _, cx| this.number_typed(minutes, cx))
                .detach();
            cx.subscribe(&input, move |this, _, event: &InputEvent, cx| match event {
                InputEvent::Up => this.step_standby(minutes, 1, cx),
                InputEvent::Down => this.step_standby(minutes, -1, cx),
                // What is no number does not stay.
                InputEvent::Submit | InputEvent::Cancel | InputEvent::Leave => {
                    this.numbers.seen = None;
                    this.show_numbers(cx);
                }
            })
            .detach();
            input
        };
        Self {
            minutes: field(true),
            brightness: field(false),
            seen: None,
        }
    }
}

/// Of a row with choices.
struct Row<T> {
    title: &'static str,
    note: &'static str,
    options: Vec<(String, T)>,
    current: T,
    /// What it is without a change, and its name.
    usual: (String, T),
    /// For a value that is not among the options.
    field: Option<Div>,
    set: fn(&mut Standby, T),
}

impl Editor {
    /// The settings that count for the deck here.
    fn standby(&self) -> Option<&Standby> {
        let daemon = self.daemon.as_ref()?;
        Some(self.own_standby().unwrap_or(&daemon.standby))
    }

    fn own_standby(&self) -> Option<&Standby> {
        let decks = &self.daemon.as_ref()?.decks;
        decks.get(&self.deck_id()?)?.standby.as_ref()
    }

    fn change_standby(&mut self, change: impl FnOnce(&mut Standby), cx: &mut Context<Self>) {
        let id = self.deck_id().unwrap_or_default();
        self.change_daemon(
            |settings| {
                let own = settings.decks.get_mut(&id);
                let own = own.and_then(|deck| deck.standby.as_mut());
                change(own.unwrap_or(&mut settings.standby));
            },
            cx,
        );
    }

    /// With settings of its own, a deck starts with the common ones.
    fn separate_standby(&mut self, separate: bool, cx: &mut Context<Self>) {
        let Some(id) = self.deck_id() else { return };
        self.change_daemon(
            |settings| {
                let own = separate.then(|| settings.standby.clone());
                let mut deck = settings.decks.remove(&id).unwrap_or_default();
                deck.standby = own;
                if deck != DeckSettings::default() {
                    settings.decks.insert(id, deck);
                }
            },
            cx,
        );
    }

    /// The fields follow a click on a choice, a reset, another deck and other programs.
    pub(super) fn show_numbers(&mut self, cx: &mut Context<Self>) {
        let Some(standby) = self.standby() else {
            return;
        };
        let now = (standby.minutes, standby.brightness);
        if self.numbers.seen.replace(now) == Some(now) {
            return;
        }
        let texts = [
            (self.numbers.minutes.clone(), minutes_text(now.0)),
            (self.numbers.brightness.clone(), now.1.to_string()),
        ];
        for (input, text) in texts {
            input.update(cx, |input, cx| {
                // Somebody types the number that is already there.
                if input.text().trim() != text {
                    input.set_text(text, cx);
                }
            });
        }
    }

    fn number_typed(&mut self, is_minutes: bool, cx: &mut Context<Self>) {
        // Not filled yet.
        if self.numbers.seen.is_none() {
            return;
        }
        let input = match is_minutes {
            true => self.numbers.minutes.clone(),
            false => self.numbers.brightness.clone(),
        };
        // The field is empty then, which is no mistake.
        let is_never = self.standby().is_some_and(|now| now.minutes == NEVER);
        if is_minutes && is_never && input.read(cx).text().trim().is_empty() {
            if input.read(cx).is_wrong() {
                input.update(cx, |input, cx| input.set_error(false, cx));
            }
            return;
        }
        let number = input.read(cx).text().trim().parse::<u16>().ok();
        let fits = if is_minutes { 1..=LONGEST } else { 0..=100 };
        match number.filter(|number| fits.contains(number)) {
            Some(number) => self.set_standby_number(is_minutes, number, cx),
            None if !input.read(cx).is_wrong() => {
                input.update(cx, |input, cx| input.set_error(true, cx));
            }
            None => {}
        }
    }

    fn set_standby_number(&mut self, is_minutes: bool, number: u16, cx: &mut Context<Self>) {
        self.change_standby(
            |standby| match is_minutes {
                true => standby.minutes = number,
                false => standby.brightness = number.min(100) as u8,
            },
            cx,
        );
    }

    fn step_standby(&mut self, is_minutes: bool, by: i16, cx: &mut Context<Self>) {
        let Some(standby) = self.standby() else {
            return;
        };
        let (now, least, most) = match is_minutes {
            true => (standby.minutes, 1, LONGEST),
            false => (standby.brightness.into(), 0, 100),
        };
        let number = now.saturating_add_signed(by).clamp(least, most);
        self.set_standby_number(is_minutes, number, cx);
    }

    /// The profile for standby, if it still exists.
    fn standby_profile(&self) -> Option<Arc<Profile>> {
        let id = self.standby()?.profile.as_ref()?;
        let mut profiles = self.document.profiles().iter();
        profiles.find(|profile| profile.id == *id).cloned()
    }

    /// One with a clock, to start with. It does not open.
    fn make_standby_profile(&mut self, cx: &mut Context<Self>) {
        let status = self.status.as_ref();
        let Some(deck) = status.and_then(Status::layout) else {
            return;
        };
        let profile = clock_profile(spot::new_id(), spot::new_id(), spot::new_id(), deck);
        let id = profile.id.clone();
        self.document.keep_profile(profile);
        self.changed(cx);
        // The daemon has to know it before the settings name it.
        self.save_now(cx);
        self.change_standby(|standby| standby.profile = Some(id), cx);
    }

    fn choose_standby_profile(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let chosen = self.standby_profile().map(|profile| profile.id.clone());
        let entries = self.document.profiles().iter().map(|profile| {
            let id = profile.id.clone();
            let is_chosen = chosen.as_ref() == Some(&id);
            let this = this.clone();
            Entry::action(profile.name.clone(), move |_, cx| {
                this.update(cx, |this, cx| {
                    this.change_standby(|standby| standby.profile = Some(id.clone()), cx);
                });
            })
            .checked(is_chosen)
        });
        let entries = entries.collect();
        self.show_menu(entries, at, window, cx);
    }

    pub(super) fn is_resting(&self) -> bool {
        self.status.as_ref().is_some_and(|status| status.standby)
    }

    pub(super) fn turn_standby(&self, is_on: bool) {
        self.link.send(Call::Command(Command::Standby { is_on }));
    }

    #[cfg(test)]
    pub(super) fn standby_texts(&self, cx: &gpui::App) -> [String; 2] {
        [&self.numbers.minutes, &self.numbers.brightness]
            .map(|input| input.read(cx).text().to_string())
    }

    // Drawing

    pub(super) fn standby_settings(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let standby = self.standby()?.clone();
        let usual = Standby::default();
        let on = standby.on;
        let control = keyboard(switch("standby", on, theme), theme).on_click(
            cx.listener(move |this, _, _, cx| this.change_standby(|standby| standby.on = !on, cx)),
        );
        let mut rows = vec![
            setting("Standby", "Darkens a deck that nobody uses", theme)
                .child(control)
                .into_any_element(),
        ];
        if on {
            let times = MINUTES.map(|value| (value.to_string(), value));
            let never = ("Only by button".to_string(), NEVER);
            let minutes = Row {
                title: "After",
                note: match standby.minutes {
                    NEVER => "With the action Standby, or the button below",
                    _ => "Minutes without use",
                },
                options: times.into_iter().chain([never]).collect(),
                current: standby.minutes,
                usual: (usual.minutes.to_string(), usual.minutes),
                field: Some(number_field(&self.numbers.minutes, "min", theme)),
                set: |standby, value| standby.minutes = value,
            };
            rows.push(self.standby_row(minutes, narrow, theme, cx));
            let shows = [
                ("Clock", StandbyShows::Clock),
                ("Black", StandbyShows::Black),
                ("Another profile", StandbyShows::Profile),
            ];
            let shows = Row {
                title: "Shows",
                note: "While nobody uses the deck",
                options: shows.map(|(name, value)| (name.into(), value)).into(),
                current: standby.shows,
                usual: ("Clock".into(), usual.shows),
                field: None,
                set: |standby, value| standby.shows = value,
            };
            rows.push(self.standby_row(shows, narrow, theme, cx));
            if standby.shows == StandbyShows::Profile {
                rows.push(self.standby_profile_row(narrow, theme, cx));
                let work = standby.items_work;
                let control = keyboard(switch("items work", work, theme), theme).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change_standby(|standby| standby.items_work = !work, cx);
                    }),
                );
                let note = match work {
                    true => "Only a touch on an empty place brings your page back",
                    false => "Now any press or touch brings your page back",
                };
                rows.push(
                    setting("Items work in standby", note, theme)
                        .child(control)
                        .into_any_element(),
                );
            }
            if standby.shows != StandbyShows::Black {
                let brightness = Row {
                    title: "Brightness in standby",
                    note: "In percent, and never brighter than in normal use",
                    options: BRIGHTNESS.map(|value| (value.to_string(), value)).into(),
                    current: standby.brightness,
                    usual: (usual.brightness.to_string(), usual.brightness),
                    field: Some(number_field(&self.numbers.brightness, "%", theme)),
                    set: |standby, value| standby.brightness = value,
                };
                rows.push(self.standby_row(brightness, narrow, theme, cx));
            }
        }
        let is_separate = self.own_standby().is_some();
        if is_separate || (self.deck_id().is_some() && (on || self.decks.len() > 1)) {
            let control = keyboard(switch("standby of deck", is_separate, theme), theme).on_click(
                cx.listener(move |this, _, _, cx| this.separate_standby(!is_separate, cx)),
            );
            let note = "What you choose here then counts for no other deck";
            rows.push(
                setting("Only for this deck", note, theme)
                    .child(control)
                    .into_any_element(),
            );
        }
        let rests = self.is_resting();
        let (name, note) = match rests {
            true => ("Wake", "The deck is in standby"),
            false => ("Start standby", "At once, until somebody uses the deck"),
        };
        let control = keyboard(button(name, theme), theme)
            .on_click(cx.listener(move |this, _, _, _| this.turn_standby(!rests)));
        rows.push(
            setting("Try it", note, theme)
                .child(control)
                .into_any_element(),
        );
        Some(settings_panel(rows, theme).into_any_element())
    }

    fn standby_row<T: std::marker::Copy + PartialEq + 'static>(
        &self,
        row: Row<T>,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Row {
            title,
            note,
            options,
            current,
            usual: (usual_name, usual),
            field,
            set,
        } = row;
        let is_long = options.len() > 6;
        let choices = options.into_iter().map(|(name, value)| {
            let selector = format!("{title} {name}");
            segment(name, value == current, theme)
                .debug_selector(|| selector)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_standby(|standby| set(standby, value), cx);
                }))
        });
        let choices: Vec<_> = choices.collect();
        let control = div()
            .flex()
            .flex_none()
            .items_center()
            // Many choices and the field are too wide for one line there.
            .when(narrow && is_long, |control| {
                control.flex_col().items_start()
            })
            .gap(px(8.))
            .child(segments(title, theme).children(choices))
            .children(field);
        let back = reset_slot(
            format!("reset {title}"),
            (current != usual).then_some(usual_name),
            theme,
            cx.listener(move |this, _, _, cx| {
                this.change_standby(|standby| set(standby, usual), cx);
            }),
        );
        let control = with_reset(control, back, narrow);
        wide_setting(title, note, control, narrow, theme).into_any_element()
    }

    fn standby_profile_row(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let profile = self.standby_profile();
        let is_set = profile.is_some();
        let name = profile.map_or("Choose…".into(), |profile| profile.name.clone());
        let choose = drop_button("standby profile", name, None, theme).on_click(cx.listener(
            |this, event: &gpui::ClickEvent, window, cx| {
                this.choose_standby_profile(event.position(), window, cx);
            },
        ));
        let make = (!is_set && self.is_deck_here()).then(|| {
            keyboard(button("Make one with a clock", theme), theme)
                .on_click(cx.listener(|this, _, _, cx| this.make_standby_profile(cx)))
        });
        let control = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .children(make)
            .child(choose);
        let note = match is_set {
            true => "Its first page",
            false => "Until you choose one, the deck shows the clock",
        };
        wide_setting("Profile", note, control, narrow, theme).into_any_element()
    }
}

fn number_field(input: &Entity<Input>, unit: &'static str, theme: Theme) -> Div {
    let focus = input.clone();
    div()
        // The unit and the edge belong to the field.
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let focus = gpui::Focusable::focus_handle(focus.read(cx), cx);
            window.focus(&focus, cx);
            window.prevent_default();
        })
        .cursor_text()
        .debug_selector(move || format!("standby {unit}"))
        .h(px(34.))
        .w(px(78.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(px(8.))
        .bg(theme.panel)
        .border_1()
        .border_color(theme.track)
        .font_family(MONO)
        .text_size(px(12.))
        .child(div().flex_1().min_w_0().child(input.clone()))
        .child(div().flex_none().text_color(theme.muted).child(unit))
}
