// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures of the user that no profile has any more.

use gpui::{AnyElement, div};
use usrdeck_core::model::Profile;
use usrdeck_pictures::{Removed, Store};

use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, setting};

#[derive(Default)]
pub(super) struct Unused {
    /// None: not counted yet.
    found: Option<Removed>,
    is_asking: bool,
}

/// `12 pictures, 3.4 MB`
fn amount(found: Removed) -> String {
    let count = match found.count {
        1 => "1 picture".to_string(),
        count => format!("{count} pictures"),
    };
    let size = found.size as f64;
    let size = if size < 1e5 {
        format!("{:.0} kB", (size / 1e3).ceil())
    } else {
        format!("{:.1} MB", size / 1e6)
    };
    format!("{count}, {size}")
}

impl Editor {
    fn read_unused(
        &mut self,
        cx: &mut Context<Self>,
        read: impl FnOnce(&Store, &[Arc<Profile>]) -> Result<Removed, String> + Send + 'static,
        then: impl FnOnce(&mut Self, Removed, &mut Context<Self>) + 'static,
    ) {
        let profiles = self.document.all_profiles();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { read(&Store::default(), &profiles) })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(found) => then(this, found, cx),
                    Err(error) => this.tell_problem(error, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn count_unused(&mut self, cx: &mut Context<Self>) {
        self.unused = Unused::default();
        self.read_unused(
            cx,
            |store, open| {
                let unused = store.unused(open.iter().map(|profile| &**profile))?;
                Ok(Removed {
                    count: unused.len(),
                    size: unused.iter().map(|picture| picture.size).sum(),
                })
            },
            |this, found, _| this.unused.found = Some(found),
        );
    }

    fn remove_unused(&mut self, cx: &mut Context<Self>) {
        self.unused = Unused::default();
        self.read_unused(
            cx,
            |store, open| store.remove_unused(open.iter().map(|profile| &**profile)),
            |this, removed, cx| {
                this.tell(format!("Removed {}.", amount(removed)), false, cx);
                this.count_unused(cx);
            },
        );
    }

    pub(super) fn unused_row(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let title = "Remove unused pictures";
        let found = self.unused.found.filter(|found| found.count > 0);
        let Some(found) = found else {
            let note = if self.unused.found.is_some() {
                "All of your own pictures are in use, or less than an hour old"
            } else {
                "Counting"
            };
            return setting(title, note, theme).into_any_element();
        };
        if !self.unused.is_asking {
            let ask = button("Remove…", theme).on_click(cx.listener(|this, _, _, cx| {
                this.unused.is_asking = true;
                cx.notify();
            }));
            let note = format!("{} in no profile", amount(found));
            return setting(title, note, theme)
                .child(keyboard(ask, theme))
                .into_any_element();
        }
        let remove = button("Remove for good", theme)
            .text_color(theme.danger)
            .on_click(cx.listener(|this, _, _, cx| this.remove_unused(cx)));
        let keep = button("Keep", theme).on_click(cx.listener(|this, _, _, cx| {
            this.unused.is_asking = false;
            cx.notify();
        }));
        setting(
            format!("Remove {}?", amount(found)),
            "Undo cannot bring them back.",
            theme,
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(keyboard(keep, theme))
                .child(keyboard(remove, theme)),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_short() {
        let text = |count, size| amount(Removed { count, size });
        assert_eq!(text(1, 900), "1 picture, 1 kB");
        assert_eq!(text(12, 3_440_000), "12 pictures, 3.4 MB");
    }
}
