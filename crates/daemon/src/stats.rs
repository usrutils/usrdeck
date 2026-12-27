// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Counts how the deck is used, when the user wants that. One file for each year, only on this
//! computer.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use jiff::civil::Date;
use usrdeck_core::ipc::Input;
use usrdeck_core::model::DeckInfo;
use usrdeck_core::stats::{Day, FORMAT, STRIP_COLUMNS, Shape, Statistics, Year};

use crate::server::private_folder;
use crate::store::{keep_aside, write};

/// From the first change until it is written.
const WRITE: Duration = Duration::from_secs(5 * 60);
/// The same when only time passed.
const WRITE_TIME: Duration = Duration::from_secs(60 * 60);
/// After this pause it is a new turn of the dial.
const TURN: Duration = Duration::from_secs(1);

pub struct Stats {
    folder: PathBuf,
    is_on: bool,
    /// What is not in the files yet.
    new: BTreeMap<i16, Year>,
    /// The largest of the decks that are or were connected.
    deck: Option<Shape>,
    /// By serial number. The time with several decks counts only once.
    decks: BTreeSet<String>,
    /// The time from here on is not counted yet. The clock stands still while the computer sleeps.
    since: Option<Instant>,
    turned: HashMap<(String, u8), Instant>,
    write_at: Option<Instant>,
}

impl Stats {
    pub fn new(folder: PathBuf, is_on: bool) -> Self {
        Self {
            folder,
            is_on,
            new: BTreeMap::new(),
            deck: None,
            decks: BTreeSet::new(),
            since: None,
            turned: HashMap::new(),
            write_at: None,
        }
    }

    /// `decks` are those that are connected.
    pub fn turn(&mut self, on: bool, decks: &[DeckInfo]) {
        if on == self.is_on {
            return;
        }
        self.write();
        self.decks.clear();
        (self.since, self.write_at) = (None, None);
        self.is_on = on;
        for deck in decks {
            self.connected(deck);
        }
    }

    pub fn connected(&mut self, deck: &DeckInfo) {
        if !self.is_on || deck.simulated {
            return;
        }
        let shape = Shape {
            name: deck.name.clone(),
            columns: deck.columns,
            rows: deck.rows,
            dials: deck.dials,
            has_strip: deck.strip.is_some(),
        };
        let keys = |shape: &Shape| u32::from(shape.columns) * u32::from(shape.rows);
        let is_first = self.decks.is_empty();
        self.decks.insert(deck.id.clone());
        let old = self.deck.as_ref().filter(|_| !is_first);
        if old.is_none_or(|old| keys(old) < keys(&shape)) {
            self.deck = Some(shape);
        }
        if !is_first {
            return;
        }
        let now = Instant::now();
        self.since = Some(now);
        self.write_at = Some(now + WRITE_TIME);
    }

    pub fn disconnected(&mut self, deck: &str) {
        if !self.decks.remove(deck) || !self.decks.is_empty() {
            return;
        }
        self.write();
        self.since = None;
        self.write_at = None;
    }

    /// For something that somebody did on the deck. False: the actions do not count either.
    pub fn count(&mut self, input: Input, deck: &DeckInfo) -> bool {
        if !self.is_on || deck.simulated {
            return false;
        }
        let now = Instant::now();
        let is_new_turn = match input {
            Input::DialTurn { dial, .. } => self
                .turned
                .insert((deck.id.clone(), dial), now)
                .is_none_or(|last| now - last > TURN),
            _ => false,
        };
        let day = self.today();
        match input {
            Input::KeyDown { key } => *day.keys.entry(key).or_default() += 1,
            Input::DialDown { dial } => day.dials.entry(dial).or_default().presses += 1,
            Input::DialTurn { dial, steps } => {
                let dial = day.dials.entry(dial).or_default();
                dial.steps += u64::from(steps.unsigned_abs());
                dial.turns += u64::from(is_new_turn);
            }
            Input::Tap { x, .. } => {
                let width = deck.strip.map_or(1, |(width, _)| width.max(1));
                let column = x * u32::from(STRIP_COLUMNS) / width;
                *day.taps.entry(column as u8).or_default() += 1;
            }
            Input::Swipe { .. } => day.swipes += 1,
            Input::KeyUp { .. } | Input::DialUp { .. } => return false,
        }
        self.write_at = Some(self.write_at.map_or(now + WRITE, |at| at.min(now + WRITE)));
        // An action is used once by a turn, however far it goes.
        is_new_turn || !matches!(input, Input::DialTurn { .. })
    }

    /// `count` came before.
    pub fn count_action(&mut self, action: &str) {
        *self.today().actions.entry(action.into()).or_default() += 1;
    }

    fn today(&mut self) -> &mut Day {
        self.day(ZonedDateTime::now().date())
    }

    fn day(&mut self, date: Date) -> &mut Day {
        let name = format!("{:02}-{:02}", date.month(), date.day());
        let year = self.new.entry(date.year()).or_default();
        year.days.entry(name).or_default()
    }

    pub fn due(&self) -> Option<Instant> {
        self.write_at
    }

    pub fn write(&mut self) {
        let now = Instant::now();
        if let Some(since) = &mut self.since {
            // What is left of a second counts the next time.
            let seconds = (now - *since).as_secs();
            *since += Duration::from_secs(seconds);
            for (date, seconds) in split(seconds, &ZonedDateTime::now()) {
                self.day(date).on += seconds;
            }
        }
        self.write_at = self.since.map(|_| now + WRITE_TIME);
        let deck = self.deck.clone();
        self.new.retain(|number, new| {
            let result = add(&self.folder, *number, new, deck.as_ref());
            if let Err(problem) = &result {
                eprintln!("usrdeckd: {problem}");
            }
            result.is_err()
        });
    }

    /// With everything until now.
    pub fn read(&mut self, year: Option<i16>) -> Result<Statistics, String> {
        self.write();
        let year = year.unwrap_or_else(|| ZonedDateTime::now().year());
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let names = files.filter_map(|file| file.file_name().into_string().ok());
        let years = names.filter_map(|name| name.strip_suffix(".json")?.parse().ok());
        let mut years: Vec<i16> = years.collect();
        years.sort_unstable();
        Ok(Statistics {
            is_on: self.is_on,
            years,
            year: load(&self.folder, year)?.unwrap_or(Year {
                format: FORMAT,
                year,
                ..Year::default()
            }),
        })
    }

    /// Forgets all years.
    pub fn delete(&mut self) -> Result<(), String> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!("cannot delete the statistics: {error}"));
            }
            _ => {}
        }
        self.new.clear();
        self.turned.clear();
        self.since = self.since.map(|_| Instant::now());
        Ok(())
    }
}

/// Adds what is new to the file of that year.
fn add(folder: &Path, number: i16, new: &Year, deck: Option<&Shape>) -> Result<(), String> {
    let mut year = load(folder, number)?.unwrap_or_default();
    (year.format, year.year) = (FORMAT, number);
    if deck.is_some() {
        year.deck = deck.cloned();
    }
    for (date, day) in &new.days {
        year.days.entry(date.clone()).or_default().add(day);
    }
    private_folder(folder)?;
    let path = folder.join(format!("{number}.json"));
    let text = serde_json::to_vec(&year).map_err(|error| error.to_string())?;
    write(&path, &text).map_err(|error| format!("cannot save {}: {error}", path.display()))
}

/// None: there is nothing from that year.
fn load(folder: &Path, number: i16) -> Result<Option<Year>, String> {
    let path = folder.join(format!("{number}.json"));
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    match serde_json::from_slice::<Year>(&text) {
        Ok(year) if year.format > FORMAT => Err(format!(
            "{} is from a newer version of usrdeck",
            path.display()
        )),
        Ok(year) => Ok(Some(year)),
        Err(error) => {
            eprintln!("usrdeckd: {} is broken: {error}", path.display());
            if keep_aside(&path) {
                Ok(None)
            } else {
                Err(format!("{} is broken", path.display()))
            }
        }
    }
}

/// The days that the seconds until now were on.
fn split(mut seconds: u64, now: &ZonedDateTime) -> Vec<(Date, u64)> {
    let mut days = Vec::new();
    let mut date = now.date();
    let mut end = now.timestamp().as_second();
    while seconds > 0 {
        let Ok(start) = date.to_zoned_datetime(now.time_zone().clone()) else {
            break;
        };
        let start = start.timestamp().as_second();
        let part = seconds.min((end - start).max(0) as u64);
        if part > 0 {
            days.push((date, part));
        }
        seconds -= part;
        end = start;
        let Ok(before) = date.yesterday() else { break };
        date = before;
    }
    days
}

#[cfg(test)]
mod tests {
    use usrdeck_core::stats::Dial;
    use usrdeck_device::Simulated;

    use super::*;
    use crate::testing::Folder;

    fn deck() -> DeckInfo {
        DeckInfo {
            simulated: false,
            ..Simulated::info()
        }
    }

    fn total(stats: &mut Stats) -> Day {
        stats.read(None).unwrap().year.total()
    }

    #[test]
    fn counts_and_keeps_it_over_a_restart() {
        let folder = Folder::new();
        let path = folder.0.join("stats");
        let mut stats = Stats::new(path.clone(), true);
        stats.connected(&deck());
        for _ in 0..2 {
            assert!(stats.count(Input::KeyDown { key: 3 }, &deck()));
            stats.count_action("builtin/clock");
            assert!(!stats.count(Input::KeyUp { key: 3 }, &deck()));
        }
        let turn = |steps| Input::DialTurn { dial: 1, steps };
        assert!(stats.count(turn(3), &deck()));
        assert!(!stats.count(turn(-4), &deck()));
        let tap = Input::Tap {
            x: 799,
            y: 0,
            long: true,
        };
        stats.count(tap, &deck());
        stats.disconnected(&deck().id);

        let mut stats = Stats::new(path, true);
        stats.connected(&deck());
        stats.count(Input::KeyDown { key: 3 }, &deck());
        let day = total(&mut stats);
        assert_eq!(day.keys, [(3, 3)].into());
        assert_eq!(day.taps, [(31, 1)].into());
        assert_eq!(day.actions, [("builtin/clock".to_owned(), 2)].into());
        let dial = Dial {
            turns: 1,
            steps: 7,
            presses: 0,
        };
        assert_eq!(day.dials, [(1, dial)].into());
        let all = stats.read(None).unwrap();
        assert_eq!(all.years, [all.year.year]);
        assert_eq!(all.year.deck.unwrap().columns, 4);

        stats.delete().unwrap();
        assert_eq!(total(&mut stats), Day::default());
        assert!(stats.read(None).unwrap().years.is_empty());
    }

    #[test]
    fn counts_nothing_without_a_wish_or_a_real_deck() {
        let folder = Folder::new();
        let path = folder.0.join("stats");
        let mut stats = Stats::new(path.clone(), false);
        stats.connected(&deck());
        assert!(!stats.count(Input::KeyDown { key: 0 }, &deck()));
        stats.turn(true, &[Simulated::info()]);
        assert!(!stats.count(Input::KeyDown { key: 0 }, &Simulated::info()));
        assert_eq!(stats.due(), None);
        stats.disconnected(&deck().id);
        assert!(!path.exists());
    }

    #[test]
    fn a_broken_file_is_kept_and_a_newer_one_left_alone() {
        let folder = Folder::new();
        let year = ZonedDateTime::now().year();
        let path = folder.0.join(format!("{year}.json"));
        fs::write(&path, "{").unwrap();
        let mut stats = Stats::new(folder.0.clone(), true);
        stats.count(Input::KeyDown { key: 0 }, &deck());
        assert_eq!(total(&mut stats).key_presses(), 1);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 2);

        let newer = r#"{"format":99,"year":2026,"days":{}}"#;
        fs::write(&path, newer).unwrap();
        stats.count(Input::KeyDown { key: 0 }, &deck());
        assert!(stats.read(None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }

    #[test]
    fn time_is_counted_on_its_day() {
        let now: ZonedDateTime = "2026-01-01T00:10:00+01:00[Europe/Berlin]".parse().unwrap();
        let days = split(3600, &now);
        let day = |year, month, day| jiff::civil::date(year, month, day);
        assert_eq!(days, [(day(2026, 1, 1), 600), (day(2025, 12, 31), 3000)]);
        assert!(split(0, &now).is_empty());
    }

    #[test]
    fn a_busy_year_is_a_small_file() {
        let day = Day {
            on: 86400,
            keys: (0..8).map(|key| (key, 1000)).collect(),
            dials: (0..4)
                .map(|dial| {
                    let counts = Dial {
                        turns: 1000,
                        steps: 10000,
                        presses: 1000,
                    };
                    (dial, counts)
                })
                .collect(),
            taps: (0..STRIP_COLUMNS).map(|column| (column, 1000)).collect(),
            swipes: 1000,
            actions: (0..40)
                .map(|number| (format!("plugin/some-action-{number}"), 1000))
                .collect(),
        };
        let year = Year {
            days: (0..366)
                .map(|day_| (day_.to_string(), day.clone()))
                .collect(),
            ..Year::default()
        };
        let size = serde_json::to_vec(&year).unwrap().len();
        assert!(size < 1_000_000, "{size} bytes");
    }
}
