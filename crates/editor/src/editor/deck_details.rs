// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Everything that is known about the connected deck.

use gpui::{AnyElement, FontWeight, div};
use usrdeck_core::crash;

use super::statistics::{facts_list, grouped};
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, keyboard, setting, settings_panel};

type Facts = Vec<(&'static str, String)>;

fn bytes(number: u64) -> String {
    let number = number as f64;
    match number {
        ..1e3 => format!("{number:.0} B"),
        ..1e6 => format!("{:.1} kB", number / 1e3),
        ..1e9 => format!("{:.1} MB", number / 1e6),
        _ => format!("{:.2} GB", number / 1e9),
    }
}

fn facts(details: &DeckDetails) -> [(&'static str, Facts); 3] {
    let (deck, about) = (&details.deck, &details.facts);
    let format = |format: &Option<usrdeck_core::deck::PictureFormat>| {
        format.as_ref().map(ToString::to_string)
    };
    let mut parts = format!("{} x {} keys", deck.columns, deck.rows);
    if deck.touch_keys > 0 {
        parts += &format!(", {} touch keys", deck.touch_keys);
    }
    if deck.dials > 0 {
        parts += &format!(", {} dials", deck.dials);
    }
    let strip = deck
        .strip
        .map(|(width, height)| format!("{width} x {height} pixels"));
    let device = [
        ("Name", Some(deck.name.clone())),
        ("Serial number", Some(deck.id.clone())),
        ("Firmware", about.firmware.clone()),
        ("Parts", Some(parts)),
        ("Key", Some(format!("{0} x {0} pixels", deck.key_size))),
        ("Touch strip", strip),
        ("Key pictures", format(&about.key_format)),
        ("Strip pictures", format(&about.strip_format)),
    ];
    let usb = about.usb.as_ref();
    let since = about.connected.and_then(|at| {
        let at = jiff::Timestamp::from_second(i64::try_from(at).ok()?).ok()?;
        let at = at.to_zoned_datetime(jiff::tz::TimeZone::system());
        Some(at.strftime("%-d %B, %H:%M").to_string())
    });
    let connection = [
        ("Maker", usb.map(|usb| usb.manufacturer.clone())),
        ("Name on USB", usb.map(|usb| usb.name.clone())),
        (
            "USB id",
            usb.map(|usb| format!("{:04x}:{:04x}", usb.vendor, usb.product)),
        ),
        ("USB version", usb.map(|usb| usb.release.clone())),
        ("Port", usb.and_then(|usb| usb.port.clone())),
        (
            "Speed",
            usb.and_then(|usb| usb.speed)
                .map(|speed| format!("{speed} Mbit/s")),
        ),
        ("Device", usb.map(|usb| usb.device.clone())),
        ("Interface", usb.map(|usb| usb.interface.to_string())),
        (
            "HID usage",
            usb.map(|usb| format!("{:04x}:{:04x}", usb.usage_page, usb.usage)),
        ),
        ("Connected", since),
    ];
    let traffic = &details.traffic;
    let has_pictures = traffic.pictures > 0;
    let limit = if details.is_slowed {
        format!("{} per second, the computer is busy", details.limit)
    } else {
        format!("{} per second", details.limit)
    };
    let pictures = [
        ("Sent", Some(grouped(traffic.pictures))),
        ("Data", Some(bytes(traffic.bytes))),
        (
            "Now",
            Some(format!("{} per second", traffic.pictures_per_second)),
        ),
        ("At most", Some(limit)),
        (
            "Time for one",
            has_pictures.then(|| {
                format!(
                    "{:.1} ms, at most {:.1} ms",
                    traffic.average_ms, traffic.longest_ms
                )
            }),
        ),
        ("Left out", Some(grouped(traffic.dropped))),
        (
            "Processor",
            details.processor.map(|part| format!("{part} % busy")),
        ),
        ("Last error", traffic.last_error.clone()),
    ];
    let known = |facts: Vec<(&'static str, Option<String>)>| -> Facts {
        let facts = facts.into_iter();
        facts
            .filter_map(|(name, value)| Some((name, value.filter(|value| !value.is_empty())?)))
            .collect()
    };
    [
        ("Deck", known(device.into())),
        ("Connection", known(connection.into())),
        ("Pictures", known(pictures.into())),
    ]
}

impl Editor {
    pub(super) fn details_page(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(details) = &self.details else {
            let text = match (&self.connection, &self.status) {
                (Connection::Online, Some(status)) if status.deck.is_some() => {
                    "This usrdeckd does not tell more about the deck."
                }
                (Connection::Online, _) => "No deck is connected.",
                _ => "The facts come from usrdeckd, which is not running.",
            };
            let line = div().px(px(16.)).text_color(theme.muted).child(text);
            return vec![line.into_any_element()];
        };
        let all = facts(details);
        let text: String = all.iter().map(|(_, facts)| crash::as_text(facts)).collect();
        let copy =
            keyboard(button("Copy", theme), theme).on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                this.tell("Copied, with the serial number.", false, cx);
            }));
        let head = setting(
            "All facts as text",
            "With the serial number, which is only yours",
            theme,
        );
        let mut parts = vec![
            settings_panel(vec![head.child(copy).into_any_element()], theme).into_any_element(),
        ];
        let sections = all.into_iter().filter(|(_, facts)| !facts.is_empty());
        parts.extend(sections.map(|(title, facts)| {
            let part = div()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().font_weight(FontWeight::BOLD).child(title))
                .child(facts_list(facts, theme));
            settings_panel(vec![part.into_any_element()], theme).into_any_element()
        }));
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sizes() {
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1_234_000), "1.2 MB");
    }
}
