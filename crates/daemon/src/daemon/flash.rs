// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The whole deck pulses in a color, because an item wants somebody to look.
//!
//! Fast or hard flashing, most of all in red, can trigger seizures. So the speed and the steps are
//! fixed here, and nothing that a provider sends can change them. More than three flashes in a
//! second count as dangerous, and this is one in two seconds.

use usrdeck_core::grant::Permission;

use super::paint::BUSY;
use super::*;
use crate::slides::blend;

/// From one step to the next one.
const STEP: Duration = Duration::from_millis(250);
/// How much of the color each step has, in percent. One round is one pulse.
const PULSE: [u8; 8] = [0, 20, 40, 60, 75, 60, 40, 20];
/// The largest change between two steps.
const MOST_AT_ONCE: u8 = 20;
const LONGEST: Duration = Duration::from_secs(60);
/// After its end, the same item has to wait this long. Every touch ends a flash and does nothing
/// else, so without this an item could take the deck away from its user.
const REST: Duration = Duration::from_secs(10);
/// The dial that ends it often turns a little further.
const QUIET: Duration = Duration::from_millis(500);
/// In percent. A deck that is darker gets this while it flashes.
const LEAST_BRIGHTNESS: u8 = 30;
const RED: [u8; 3] = [255, 0, 0];

#[derive(Default)]
pub(super) struct Flash {
    /// Who wants it, with the provider of each. It goes on until all of them have enough.
    items: Vec<(String, String)>,
    color: [u8; 3],
    since: Option<Instant>,
    /// In percent, as the deck shows it now.
    part: u8,
    /// When to look at the next step.
    next: Option<Instant>,
    /// What is made already: the picture without the color, and with a part of it.
    made: HashMap<(Part, u8), [Arc<RgbaImage>; 2]>,
    /// When it ended for an item.
    ended: HashMap<String, Instant>,
    /// Until then, dials do nothing.
    quiet_until: Option<Instant>,
}

impl Flash {
    pub(super) fn is_on(&self) -> bool {
        self.since.is_some()
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.next
    }

    /// The picture with as much color as it has now.
    pub(super) fn over(&mut self, part: Part, picture: &Arc<RgbaImage>) -> Arc<RgbaImage> {
        if self.part == 0 {
            return picture.clone();
        }
        if let Some([below, made]) = self.made.get(&(part, self.part))
            && Arc::ptr_eq(below, picture)
        {
            return made.clone();
        }
        let [red, green, blue] = self.color;
        let (width, height) = picture.dimensions();
        let color = RgbaImage::from_pixel(width, height, image::Rgba([red, green, blue, 255]));
        let mut new = picture.as_ref().clone();
        blend(&mut new, &color, f32::from(self.part) / 100.);
        let new = Arc::new(new);
        let kept = [picture.clone(), new.clone()];
        self.made.insert((part, self.part), kept);
        new
    }
}

/// How much of the color there is after this time, in percent.
fn part_after(passed: Duration) -> u8 {
    let step = passed.as_millis() / STEP.as_millis();
    PULSE[(step % PULSE.len() as u128) as usize]
}

fn parse(color: &str) -> Option<[u8; 3]> {
    let digits = color.strip_prefix('#').filter(|text| text.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some([red, green, blue])
}

impl Daemon {
    pub(super) fn flash_from(
        &mut self,
        provider: &str,
        name: &str,
        is_on: bool,
        color: Option<&str>,
    ) {
        let Some(id) = self.turn_to_item(name) else {
            return;
        };
        if !is_on {
            let flash = &mut self.desk.flash;
            let before = flash.items.len();
            flash
                .items
                .retain(|(item, own)| *item != id || own != provider);
            if before > 0 && flash.items.is_empty() {
                self.stop_flash();
            }
            return;
        }
        if let Err(problem) = self.may_flash(provider, &id) {
            eprintln!("usrdeckd: {provider}: cannot flash: {problem}");
            return;
        }
        let now = Instant::now();
        let flash = &mut self.desk.flash;
        flash.ended.retain(|_, at| now < *at + REST);
        if self.desk.screen.is_none() || flash.ended.contains_key(&id) {
            return;
        }
        if !flash.items.iter().any(|(item, _)| *item == id) {
            flash.items.push((id, provider.to_owned()));
        }
        let color = color.and_then(parse).unwrap_or(RED);
        if color != flash.color {
            flash.made.clear();
            flash.color = color;
        }
        if !flash.is_on() {
            (flash.since, flash.next) = (Some(now), Some(now + STEP));
            self.send_brightness();
        }
    }

    fn may_flash(&self, provider: &str, id: &str) -> Result<(), String> {
        let item = self.profile().and_then(|profile| profile.find(id));
        let item = item.ok_or("this item is not in the open profile")?;
        if provider_of(&item.action) != provider {
            return Err("this item belongs to somebody else".into());
        }
        let mut workers = self.workers.iter();
        if workers.any(|worker| worker.name == provider && worker.is_plugin) {
            let granted = self.granted_to(provider)?;
            if !granted.contains(&Permission::Deck) {
                return Err("it needs the permission deck".into());
            }
        }
        Ok(())
    }

    /// Ends it for all. They hear about it, because somebody touched the deck or it was too long.
    fn end_flash(&mut self, now: Instant) {
        for (item, provider) in std::mem::take(&mut self.desk.flash.items) {
            self.desk.flash.ended.insert(item.clone(), now);
            self.send_to(&provider, ToProvider::FlashEnded { item });
        }
        self.stop_flash();
    }

    fn stop_flash(&mut self) {
        let flash = &mut self.desk.flash;
        if !flash.is_on() {
            return;
        }
        *flash = Flash {
            ended: std::mem::take(&mut flash.ended),
            quiet_until: flash.quiet_until,
            ..Flash::default()
        };
        self.send_brightness();
        self.send_all_pictures();
    }

    /// True: the touch was for the flash, and does nothing else.
    pub(super) fn flash_input(&mut self, input: Input, connection: Option<u64>) -> bool {
        let now = Instant::now();
        let is_quiet = self.desk.flash.quiet_until.is_some_and(|until| now < until);
        if is_quiet && matches!(input, Input::DialTurn { .. }) {
            return true;
        }
        if !self.desk.flash.is_on() {
            return false;
        }
        let held = Held {
            items: Vec::new(),
            connection,
        };
        match input {
            // Somebody let go of what was down before.
            Input::KeyUp { .. } | Input::DialUp { .. } => return false,
            // The release has nobody either.
            Input::KeyDown { key } => {
                self.desk.keys.entry(key).or_insert(held);
            }
            Input::DialDown { dial } => {
                self.desk.dials.entry(dial).or_insert(held);
            }
            Input::DialTurn { .. } | Input::Tap { .. } | Input::Swipe { .. } => {}
        }
        self.desk.flash.quiet_until = Some(now + QUIET);
        self.end_flash(now);
        true
    }

    /// After a change of the items: only those of the open profile can flash.
    pub(super) fn check_flash(&mut self) {
        if !self.desk.flash.is_on() {
            return;
        }
        let profile = self.store.get(&self.desk.state.profile);
        let workers = &self.workers;
        let is_there = |(item, provider): &(String, String)| {
            profile.is_some_and(|profile| profile.find(item).is_some())
                && workers.iter().any(|worker| worker.name == *provider)
        };
        let has_screen = self.desk.screen.is_some();
        let items = &mut self.desk.flash.items;
        items.retain(|item| has_screen && is_there(item));
        if items.is_empty() {
            self.stop_flash();
        }
    }

    pub(super) fn do_what_is_due_for_flash(&mut self, now: Instant) {
        let flash = &mut self.desk.flash;
        let (Some(since), Some(next)) = (flash.since, flash.next) else {
            return;
        };
        if now < next {
            return;
        }
        let passed = now.saturating_duration_since(since);
        if passed >= LONGEST {
            return self.end_flash(now);
        }
        let screen = self.desk.screen.as_ref();
        if screen.is_some_and(|screen| screen.is_busy()) {
            // A slow deck gets fewer steps, but the pulse is not faster.
            flash.next = Some(now + BUSY);
            return;
        }
        // Also when steps are left out, no change is a hard one.
        let wanted = part_after(passed);
        let part = wanted.clamp(
            flash.part.saturating_sub(MOST_AT_ONCE),
            flash.part + MOST_AT_ONCE,
        );
        let is_new = std::mem::replace(&mut flash.part, part) != part;
        let steps = passed.as_millis() / STEP.as_millis() + 1;
        let next = since + STEP * u32::try_from(steps).unwrap_or(u32::MAX);
        self.desk.flash.next = Some(next.max(now + self.frame()));
        if is_new {
            self.send_all_pictures();
        }
    }

    fn send_all_pictures(&mut self) {
        let deck = self.layout_deck();
        let keys = (0..deck.keys()).map(Part::Key);
        for part in keys.chain(deck.strip.map(|_| Part::Strip)) {
            let picture = self.desk.pictures.entry(part);
            let picture = picture
                .or_insert_with(|| Arc::new(blank(size(part, &deck))))
                .clone();
            self.send_picture(part, picture);
        }
    }

    /// To the deck, but not to the editor.
    pub(super) fn send_picture(&mut self, part: Part, picture: Arc<RgbaImage>) {
        let Some(screen) = &self.desk.screen else {
            return;
        };
        let picture = self.desk.flash.over(part, &picture);
        match part {
            Part::Key(key) => screen.set_key(key, picture),
            Part::Strip => screen.set_strip(picture),
        }
    }

    pub(super) fn send_brightness(&self) {
        let wanted = self.desk.state.brightness;
        let percent = if self.desk.flash.is_on() {
            wanted.max(LEAST_BRIGHTNESS)
        } else {
            wanted
        };
        if let Some(screen) = &self.desk.screen {
            screen.set_brightness(percent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_slow_and_soft() {
        let part = |ms: u64| i32::from(part_after(Duration::from_millis(ms)));
        let mut peaks = 0;
        for ms in 1..10_000 {
            // No jump, also from one pulse to the next.
            assert!(
                (part(ms) - part(ms - 1)).abs() <= MOST_AT_ONCE.into(),
                "{ms}"
            );
            if part(ms) == 75 && part(ms - 1) < 75 {
                peaks += 1;
            }
        }
        assert_eq!(peaks, 5);
        assert_eq!(part(0), 0);
    }

    #[test]
    fn colors() {
        assert_eq!(parse("#ff8001"), Some([255, 128, 1]));
        for bad in ["red", "#ff80", "#gg0000", "#ff800100", "#é000"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_step_is_made_once() {
        let mut flash = Flash {
            color: RED,
            part: 20,
            ..Flash::default()
        };
        let picture = Arc::new(blank((4, 4)));
        let first = flash.over(Part::Strip, &picture);
        assert!(first.get_pixel(0, 0)[0] > 40);
        assert!(Arc::ptr_eq(&first, &flash.over(Part::Strip, &picture)));
        let other = Arc::new(blank((4, 4)));
        assert!(!Arc::ptr_eq(&first, &flash.over(Part::Strip, &other)));
        flash.part = 0;
        assert!(Arc::ptr_eq(&other, &flash.over(Part::Strip, &other)));
    }
}
