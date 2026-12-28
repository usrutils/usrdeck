// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Notifications of the computer on the deck, on the page of its settings.

use gpui::{AnyElement, div};
use usrdeck_core::notice::{Notices, PROBLEM};

use super::settings_page::{choice_row_of, with_reset};
use super::*;
use crate::theme::Theme;
use crate::widgets::{
    button, keyboard, reset_slot, segment, setting, settings_panel, switch, wide_setting,
};

/// A switch in the group: title, note, what it is now and how to change it.
type Row = (&'static str, &'static str, bool, fn(&mut Notices, bool));

impl Editor {
    /// Asks again for the apps, because more of them can have sent something.
    pub(super) fn ask_for_notice_apps(&self) {
        if self.daemon.as_ref().is_some_and(|daemon| daemon.notices.on) {
            self.link.send(Call::NoticeApps);
        }
    }

    fn notice_switch(
        (title, note, is_on, set): Row,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = keyboard(switch(title, is_on, theme), theme);
        let control = control.on_click(cx.listener(move |this, _, _, cx| {
            this.change_daemon(|settings| set(&mut settings.notices, !is_on), cx);
        }));
        setting(title, note, theme)
            .child(control)
            .into_any_element()
    }

    pub(super) fn notice_settings(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let notices = &self.daemon.as_ref()?.notices;
        if let Some(problem) = PROBLEM {
            let row = setting("Notifications on the deck", problem, theme);
            return Some(settings_panel(vec![row.into_any_element()], theme).into_any_element());
        }
        let first: Row = (
            "Notifications on the deck",
            "Those of the computer, over the touch strip for a moment. Everybody who sees the \
             deck can read them.",
            notices.on,
            |notices, is_on| notices.on = is_on,
        );
        let mut rows = vec![Self::notice_switch(first, theme, cx)];
        if notices.on {
            rows.push(choice_row_of(
                "Seconds on the deck",
                ("A tap closes one earlier, and a swipe closes all", 1),
                [("3", 3), ("5", 5), ("8", 8), ("15", 15), ("30", 30)],
                notices.seconds,
                |settings, value| settings.notices.seconds = value,
                (narrow, theme),
                cx,
            ));
            let more: [Row; 3] = [
                (
                    "Only the app",
                    "With its picture, but without what the notification says",
                    notices.private,
                    |notices, is_on| notices.private = is_on,
                ),
                (
                    "On a key too",
                    "For decks without a touch strip: on the last key of the first row",
                    notices.on_key,
                    |notices, is_on| notices.on_key = is_on,
                ),
                (
                    "Wake the deck",
                    "Otherwise none come in standby",
                    notices.wake,
                    |notices, is_on| notices.wake = is_on,
                ),
            ];
            rows.extend(more.map(|row| Self::notice_switch(row, theme, cx)));
            rows.push(self.notice_apps_row(notices, narrow, theme, cx));
        }
        let show = keyboard(button("Show an example", theme), theme)
            .on_click(cx.listener(|this, _, _, _| this.link.send(Call::ShowNotice)));
        let row = setting(
            "Try it",
            "On all decks, also while the switch is off",
            theme,
        );
        rows.push(row.child(show).into_any_element());
        Some(settings_panel(rows, theme).into_any_element())
    }

    /// The apps that sent something, and those that are left out.
    fn notice_apps_row(
        &self,
        notices: &Notices,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seen = self.notice_apps.iter();
        let seen = seen.filter(|app| !notices.leaves_out(app));
        let mut apps: Vec<&String> = notices.without.iter().chain(seen).collect();
        apps.sort_by_cached_key(|app| app.to_lowercase());
        let note = match apps.is_empty() {
            true => "An app is here after its first notification",
            false => "Choose the apps that do not come up on the deck",
        };
        let mut chips = Vec::new();
        for app in apps {
            let is_out = notices.leaves_out(app);
            let (name, app) = (app.clone(), app.clone());
            let chip = segment(app.clone(), is_out, theme)
                .debug_selector(move || format!("leave out {name}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let change = |settings: &mut DaemonSettings| {
                        let without = &mut settings.notices.without;
                        match is_out {
                            true => without.retain(|name| *name != app),
                            false => without.push(app.clone()),
                        }
                    };
                    this.change_daemon(change, cx);
                }));
            chips.push(chip);
        }
        let chips = div()
            .flex()
            .flex_wrap()
            .max_w(px(360.))
            .gap(px(4.))
            .children(chips);
        let back = reset_slot(
            "reset leave out",
            (!notices.without.is_empty()).then(|| "None".into()),
            theme,
            cx.listener(|this, _, _, cx| {
                this.change_daemon(|settings| settings.notices.without.clear(), cx);
            }),
        );
        let control = with_reset(chips, back, narrow);
        wide_setting("Leave out", note, control, narrow, theme).into_any_element()
    }
}
