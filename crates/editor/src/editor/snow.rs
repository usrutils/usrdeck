// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Snow over the deck, on the page of its settings.

use gpui::AnyElement;
use usrdeck_core::sky::{Amount, ChosenHalf, Half, HalfFrom, Kind, SnowWhen, Winter};

use super::settings_page::choice_row_of;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, setting, settings_panel};

/// What "In winter" means here.
fn words_of(winter: &Winter) -> String {
    let from = match winter.from {
        HalfFrom::Chosen => "",
        HalfFrom::Weather => ", by the place of the Weather plugin",
        HalfFrom::Zone => ", by your time zone",
    };
    let months = match winter.half {
        Some(Half::North) => "December to February, in the north",
        Some(Half::South) => "June to August, in the south",
        Some(Half::Equator) => {
            return format!(
                "There is no winter so near to the equator{from}. Choose north or south."
            );
        }
        None => return "Your time zone does not say where you are. Choose north or south.".into(),
    };
    let now = if winter.is_winter {
        "It is winter now."
    } else {
        "It is not winter now."
    };
    format!("{months}{from}. {now}")
}

impl Editor {
    pub(super) fn snow_settings(
        &self,
        narrow: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let snow = &self.daemon.as_ref()?.snow;
        let mut rows = vec![choice_row_of(
            "Snow on the deck",
            ("Falls over all pictures", 0),
            [
                ("Off", SnowWhen::Off),
                ("In winter", SnowWhen::InWinter),
                ("Always", SnowWhen::Always),
            ],
            snow.when,
            |settings, value| settings.snow.when = value,
            (narrow, theme),
            cx,
        )];
        if snow.when != SnowWhen::Off {
            rows.push(choice_row_of(
                "How much snow",
                ("", 1),
                [
                    ("Little", Amount::Little),
                    ("Medium", Amount::Medium),
                    ("Much", Amount::Much),
                ],
                snow.amount,
                |settings, value| settings.snow.amount = value,
                (narrow, theme),
                cx,
            ));
        }
        if snow.when == SnowWhen::InWinter {
            rows.push(choice_row_of(
                "Where you live",
                ("For the months of the winter", 0),
                [
                    ("Automatic", ChosenHalf::Auto),
                    ("North", ChosenHalf::North),
                    ("South", ChosenHalf::South),
                ],
                snow.half,
                |settings, value| settings.snow.half = value,
                (narrow, theme),
                cx,
            ));
            let words = self.winter.as_ref().map(words_of);
            rows.extend(words.map(|words| setting("Winter", words, theme).into_any_element()));
        }
        let show = keyboard(button("Let it snow", theme), theme).on_click(
            cx.listener(|this, _, _, _| this.link.send(Call::ShowFall { kind: Kind::Snow })),
        );
        let row = setting(
            "Try it",
            "For eight seconds on all decks, also while it is off",
            theme,
        );
        rows.push(row.child(show).into_any_element());
        Some(settings_panel(rows, theme).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_winter_is_explained() {
        let words = |half, from, is_winter| {
            words_of(&Winter {
                half,
                from,
                is_winter,
            })
        };
        assert_eq!(
            words(Some(Half::North), HalfFrom::Zone, true),
            "December to February, in the north, by your time zone. It is winter now."
        );
        assert_eq!(
            words(Some(Half::South), HalfFrom::Chosen, false),
            "June to August, in the south. It is not winter now."
        );
        for half in [None, Some(Half::Equator)] {
            assert!(words(half, HalfFrom::Zone, false).ends_with("Choose north or south."));
        }
    }
}
