// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Processor, memory, temperature, graphics card and network. It reads only what it shows.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;
use usrdeck_core::draw::Area;
use usrdeck_core::show::ChangeKind;
use usrdeck_core::units::{Data, Temperature, Units};

use super::gpu::Gpu;
use super::{Action, Context, Now};
use crate::change;
use crate::dress::{self, Level, Progress, Shows};
use crate::fields;
use crate::pen::{ACCENT, DANGER, MUTED, Pen, TEXT, TRACK, YELLOW, area, size};
use crate::worker::{number, switch, text};

const HISTORY: usize = 40;
/// Less traffic than this is not worth a full chart, in bytes for each second.
const QUIET: f32 = 1_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum What {
    Cpu,
    Memory,
    Used,
    Heat,
    Gpu,
    Vram,
    VramUsed,
    GpuHeat,
    Download,
    Upload,
}

const ALL: [What; 10] = [
    What::Cpu,
    What::Memory,
    What::Used,
    What::Heat,
    What::Gpu,
    What::Vram,
    What::VramUsed,
    What::GpuHeat,
    What::Download,
    What::Upload,
];
/// In the picture with several rows.
const ROWS: [What; 3] = [What::Cpu, What::Memory, What::Heat];

impl What {
    fn id(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Used => "used",
            Self::Heat => "temperature",
            Self::Gpu => "gpu",
            Self::Vram => "vram",
            Self::VramUsed => "vram-used",
            Self::GpuHeat => "gpu-temperature",
            Self::Download => "download",
            Self::Upload => "upload",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Cpu => "Processor",
            Self::Memory => "Memory",
            Self::Used => "Memory by size",
            Self::Heat => "Temperature of the processor",
            Self::Gpu => "Graphics card",
            Self::Vram => "Graphics memory",
            Self::VramUsed => "Graphics memory by size",
            Self::GpuHeat => "Temperature of the graphics card",
            Self::Download => "Download",
            Self::Upload => "Upload",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory | Self::Used => "Memory",
            Self::Heat => "Heat",
            Self::Gpu => "GPU",
            Self::Vram | Self::VramUsed => "VRAM",
            Self::GpuHeat => "GPU heat",
            Self::Download => "Down",
            Self::Upload => "Up",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory | Self::Used | Self::Vram | Self::VramUsed => "memory",
            Self::Heat | Self::GpuHeat => "thermometer-simple",
            Self::Gpu => "graphics-card",
            Self::Download => "arrow-down",
            Self::Upload => "arrow-up",
        }
    }

    fn is_traffic(self) -> bool {
        matches!(self, Self::Download | Self::Upload)
    }

    fn is_of_gpu(self) -> bool {
        matches!(
            self,
            Self::Gpu | Self::Vram | Self::VramUsed | Self::GpuHeat
        )
    }
}

pub fn info() -> ActionInfo {
    let mut what: Vec<(&str, &str)> = ALL.iter().map(|one| (one.id(), one.label())).collect();
    what.push(("all", "Processor, memory and temperature"));
    what.push(("turns", "Several in turn"));
    let mut settings = vec![
        fields::choice("what", "Show", &what),
        dress::label_field(),
        dress::long_field(),
        fields::switch("unit", "Show unit", true),
    ];
    settings.extend(dress::progress_fields());
    for one in ALL {
        let is_on = matches!(one, What::Cpu | What::Memory);
        let field = fields::switch(&format!("turn-{}", one.id()), one.label(), is_on);
        settings.push(fields::note(field, "For several in turn"));
    }
    settings.push(fields::note(
        fields::number("seconds", "Seconds for each", 5, (0, 600, 1)),
        "For several in turn. 0 changes only with a press, a tap or the dial.",
    ));
    settings.push(fields::note(change::field(), "For several in turn"));
    settings.push(fields::advanced(fields::number(
        "every",
        "Seconds between two readings",
        2,
        (1, 60, 1),
    )));
    fields::action(
        "builtin/monitor",
        "System monitor",
        "System",
        "cpu",
        fields::ALL,
        "How busy and how warm the computer is",
        settings,
    )
}

/// Busy and all time of the processor since the start.
type Times = (u64, u64);
/// Received and sent bytes since the start, and when they were read.
type Traffic = (u64, u64, Duration);

struct Turn {
    from: usize,
    back: bool,
    at: Duration,
}

pub struct Monitor {
    what: Vec<What>,
    rows: bool,
    every: Duration,
    due: Option<Duration>,
    times: Option<Times>,
    traffic: Option<Traffic>,
    sensor: Option<PathBuf>,
    gpu: Option<Gpu>,
    /// The last readings of what is shown. Without a value the computer does not tell it.
    history: HashMap<What, VecDeque<f32>>,
    now: HashMap<What, f32>,
    /// All memory in bytes.
    memory: f32,
    /// The same of the graphics card.
    vram: f32,
    unit: bool,

    /// Which of several is open.
    open: usize,
    since: Duration,
    stay: Option<Duration>,
    change: ChangeKind,
    turn: Option<Turn>,
}

struct Reading {
    what: What,
    value: String,
    unit: String,
    part: f32,
}

impl Reading {
    fn color(&self) -> &'static str {
        if self.what.is_traffic() {
            ACCENT
        } else {
            color(self.part)
        }
    }
}

/// `3.4` and `GB`. Two or three digits are enough to see how much it is.
fn bytes(value: f32, units: Units) -> (String, &'static str) {
    let (step, names) = match units.data {
        Data::Gb => (1000.0, ["B", "kB", "MB", "GB", "TB"]),
        _ => (1024.0, ["B", "KiB", "MiB", "GiB", "TiB"]),
    };
    let mut value = value.max(0.0);
    let mut place = 0;
    // 999.6 would be written as 1000.
    while value >= 999.5 && place + 1 < names.len() {
        value /= step;
        place += 1;
    }
    let digits = usize::from(value < 9.95 && place > 0);
    (format!("{value:.digits$}"), names[place])
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            what: vec![What::Cpu],
            rows: false,
            every: Duration::from_secs(2),
            due: None,
            times: None,
            traffic: None,
            sensor: None,
            gpu: None,
            history: HashMap::new(),
            now: HashMap::new(),
            memory: 0.0,
            vram: 0.0,
            unit: true,
            open: 0,
            since: Duration::ZERO,
            stay: None,
            change: ChangeKind::Fade,
            turn: None,
        }
    }

    fn read(&mut self, now: Duration) {
        let file = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let has = |what| self.what.contains(&what);
        let mut found = HashMap::new();
        if has(What::Cpu)
            && let Some(times) = cpu_times(&file("/proc/stat"))
        {
            let load = self.times.and_then(|before| load(before, times));
            found.extend(load.map(|load| (What::Cpu, load)));
            self.times = Some(times);
        }
        if has(What::Memory) || has(What::Used) {
            let info = file("/proc/meminfo");
            if let Some((used, all)) = memory(&info) {
                self.memory = all;
                found.insert(What::Memory, used / all);
                found.insert(What::Used, used);
            }
        }
        if has(What::Heat) {
            let read = |sensor: &PathBuf| -> Option<f32> {
                std::fs::read_to_string(sensor).ok()?.trim().parse().ok()
            };
            let heat = self.sensor.as_ref().and_then(read);
            found.extend(heat.map(|heat| (What::Heat, heat / 1000.0)));
        }
        if let Some(gpu) = &self.gpu {
            let reading = gpu.read();
            found.extend(reading.load.map(|load| (What::Gpu, load)));
            found.extend(reading.heat.map(|heat| (What::GpuHeat, heat)));
            if let Some((used, all)) = reading.memory {
                self.vram = all;
                found.insert(What::Vram, used / all);
                found.insert(What::VramUsed, used);
            }
        }
        if has(What::Download) || has(What::Upload) {
            let (down, up) = traffic(&file("/proc/net/dev"), |name| {
                // Bridges and tunnels would count the same bytes again.
                Path::new("/sys/class/net")
                    .join(name)
                    .join("device")
                    .exists()
            });
            if let Some((old_down, old_up, at)) = self.traffic {
                let seconds = now.saturating_sub(at).as_secs_f32().max(0.1);
                let rate = |new: u64, old| new.saturating_sub(old) as f32 / seconds;
                found.insert(What::Download, rate(down, old_down));
                found.insert(What::Upload, rate(up, old_up));
            }
            self.traffic = Some((down, up, now));
        }
        for what in &self.what {
            let history = self.history.entry(*what).or_default();
            history.extend(found.get(what));
            while history.len() > HISTORY {
                history.pop_front();
            }
        }
        self.now = found;
    }

    /// From nothing to full.
    fn part(&self, what: What, value: f32) -> f32 {
        match what {
            What::Cpu | What::Memory | What::Gpu | What::Vram => value,
            What::Used => value / self.memory.max(1.0),
            What::VramUsed => value / self.vram.max(1.0),
            What::Heat | What::GpuHeat => warmth(value),
            // Nobody knows how fast the network can be, so it is the most of the last time.
            What::Download | What::Upload => {
                let most = self.history.get(&what).into_iter().flatten();
                value / most.copied().fold(QUIET, f32::max)
            }
        }
    }

    fn reading(&self, what: What, units: Units) -> Reading {
        let now = self.now.get(&what).copied();
        let (value, unit) = match (now, what) {
            (None, _) => ("-".into(), ""),
            (Some(part), What::Cpu | What::Memory | What::Gpu | What::Vram) => {
                (format!("{:.0}", part * 100.0), "%")
            }
            (Some(value), What::Used | What::VramUsed) => bytes(value, units),
            (Some(value), What::Download | What::Upload) => {
                // Single bytes would only flicker.
                let step = if units.data == Data::Gb {
                    1000.0
                } else {
                    1024.0
                };
                bytes(value.max(step), units)
            }
            (Some(degrees), What::Heat | What::GpuHeat) => match units.temperature {
                Temperature::Fahrenheit => (format!("{:.0}", degrees * 1.8 + 32.0), "°F"),
                _ => (format!("{degrees:.0}"), "°C"),
            },
        };
        let unit = match (self.unit, what.is_traffic()) {
            (false, _) => String::new(),
            (true, true) if !unit.is_empty() => format!("{unit}/s"),
            _ => unit.into(),
        };
        Reading {
            what,
            value,
            unit,
            part: now.map_or(0.0, |now| self.part(what, now)).clamp(0.0, 1.0),
        }
    }

    /// Goes to another one of several.
    fn step(&mut self, steps: i32, now: Now) {
        let count = self.what.len();
        if self.rows || count < 2 || steps == 0 {
            return;
        }
        let to = (self.open as i32 + steps).rem_euclid(count as i32) as usize;
        self.turn = (to != self.open).then_some(Turn {
            from: self.open,
            back: steps < 0,
            at: now.boot,
        });
        self.open = to;
        self.since = now.boot;
    }

    fn next_turn(&self) -> Option<Duration> {
        let stay = self.stay.filter(|_| !self.rows && self.what.len() > 1)?;
        Some(self.since + stay)
    }
}

/// From cool to as hot as processors get, 30 to 100 degrees.
fn warmth(degrees: f32) -> f32 {
    ((degrees - 30.0) / 70.0).clamp(0.0, 1.0)
}

fn color(part: f32) -> &'static str {
    match part {
        part if part >= 0.9 => DANGER,
        part if part >= 0.7 => YELLOW,
        _ => ACCENT,
    }
}

fn cpu_times(stat: &str) -> Option<Times> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    // The last two are in the first ones already.
    let numbers = line.split_whitespace().take(8);
    let numbers: Vec<u64> = numbers.filter_map(|number| number.parse().ok()).collect();
    let all: u64 = numbers.iter().sum();
    let idle = numbers.get(3)? + numbers.get(4)?;
    Some((all - idle, all))
}

fn load(before: Times, now: Times) -> Option<f32> {
    let all = now.1.checked_sub(before.1).filter(|all| *all > 0)?;
    Some((now.0.saturating_sub(before.0) as f32 / all as f32).min(1.0))
}

/// Used and all memory in bytes.
fn memory(info: &str) -> Option<(f32, f32)> {
    let get = |name: &str| {
        let mut lines = info.lines();
        let line = lines.find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<f32>().ok()
    };
    let all = get("MemTotal:").filter(|all| *all > 0.0)?;
    Some(((all - get("MemAvailable:")?) * 1024.0, all * 1024.0))
}

/// Received and sent bytes of all devices together.
fn traffic(table: &str, counts: impl Fn(&str) -> bool) -> (u64, u64) {
    let devices = table.lines().filter_map(|line| {
        let (name, numbers) = line.split_once(':')?;
        if !counts(name.trim()) {
            return None;
        }
        let mut numbers = numbers.split_whitespace();
        let down: u64 = numbers.next()?.parse().ok()?;
        let up: u64 = numbers.nth(7)?.parse().ok()?;
        Some((down, up))
    });
    devices.fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1))
}

/// All values for others, see `services`.
pub struct Readings {
    monitor: Monitor,
    start: Instant,
    count: u32,
}

impl Readings {
    pub fn new() -> Self {
        let mut monitor = Monitor::new();
        monitor.what = ALL.into();
        monitor.sensor = find_sensor(Path::new("/sys/class/hwmon"));
        monitor.gpu = Gpu::find();
        Self {
            monitor,
            start: Instant::now(),
            count: 0,
        }
    }

    pub fn read(&mut self) {
        self.monitor.read(self.start.elapsed());
        self.count += 1;
    }

    /// Load and traffic are the difference between two readings.
    pub fn is_complete(&self) -> bool {
        self.count > 1
    }

    /// Percent, bytes, degrees Celsius and bytes for each second.
    pub fn values(&self) -> Value {
        let value = |what, factor: f64| {
            let value = self.monitor.now.get(&what).copied().map(f64::from);
            value.map(|value| (value * factor * 10.0).round() / 10.0)
        };
        let memory = value(What::Used, 1.0).map(|_| f64::from(self.monitor.memory));
        let vram = value(What::VramUsed, 1.0).map(|_| f64::from(self.monitor.vram));
        serde_json::json!({
            "cpu": value(What::Cpu, 100.0),
            "memory": value(What::Memory, 100.0),
            "memory_used": value(What::Used, 1.0),
            "memory_all": memory,
            "temperature": value(What::Heat, 1.0),
            "gpu": value(What::Gpu, 100.0),
            "vram": value(What::Vram, 100.0),
            "vram_used": value(What::VramUsed, 1.0),
            "vram_all": vram,
            "gpu_temperature": value(What::GpuHeat, 1.0),
            "download": value(What::Download, 1.0),
            "upload": value(What::Upload, 1.0),
        })
    }
}

/// The sensor of the processor among all of the computer.
fn find_sensor(folder: &Path) -> Option<PathBuf> {
    let chips = std::fs::read_dir(folder).ok()?.flatten();
    let mut found: Vec<(usize, PathBuf)> = chips
        .filter_map(|chip| {
            let chip = chip.path();
            let name = std::fs::read_to_string(chip.join("name")).ok()?;
            let known = ["k10temp", "zenpower", "coretemp", "cpu_thermal", "acpitz"];
            let place = known.iter().position(|known| *known == name.trim())?;
            let sensor = chip.join("temp1_input");
            sensor.exists().then_some((place, sensor))
        })
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, sensor)| sensor)
}

impl Action for Monitor {
    fn settings(&mut self, settings: &Value) {
        let what = text(settings, "what", "cpu");
        let chosen: Vec<What> = match what {
            "all" => ROWS.into(),
            "turns" => {
                let is_on = |what: &What| {
                    let key = format!("turn-{}", what.id());
                    switch(settings, &key, matches!(what, What::Cpu | What::Memory))
                };
                ALL.into_iter().filter(is_on).collect()
            }
            what => ALL.into_iter().filter(|one| one.id() == what).collect(),
        };
        self.what = if chosen.is_empty() {
            vec![What::Cpu]
        } else {
            chosen
        };
        self.rows = what == "all";
        self.open = self.open.min(self.what.len() - 1);
        self.turn = None;
        let has = |what: &What| self.what.contains(what);
        self.history.retain(|what, _| has(what));
        self.unit = switch(settings, "unit", true);
        self.change = change::kind(text(settings, "change", "fade"));
        let stay = number(settings, "seconds", 5.0).clamp(0.0, 3600.0);
        self.stay = (stay >= 1.0).then(|| Duration::from_secs_f64(stay));
        let every = number(settings, "every", 2.0).clamp(1.0, 60.0);
        self.every = Duration::from_secs_f64(every);
        self.sensor = if has(&What::Heat) {
            find_sensor(Path::new("/sys/class/hwmon"))
        } else {
            None
        };
        if !self.what.iter().any(|what| what.is_of_gpu()) {
            self.gpu = None;
        } else if self.gpu.is_none() {
            self.gpu = Gpu::find();
        }
        self.due = None;
        let now = Now::get().boot;
        self.since = now;
        self.read(now);
    }

    fn press(&mut self, cx: &Context) {
        self.step(1, cx.now);
    }

    fn turn(&mut self, steps: i32, _pressed: bool, cx: &Context) {
        self.step(steps, cx.now);
    }

    fn tick(&mut self, cx: &Context) {
        if self.due.is_some_and(|due| cx.now.boot >= due) {
            self.due = None;
            self.read(cx.now.boot);
        }
        if self.next_turn().is_some_and(|next| cx.now.boot >= next) {
            self.step(1, cx.now);
        }
    }

    fn draw(&mut self, pen: &mut Pen, now: Now) {
        if self.due.is_none() {
            // Soon after the first reading, because the load needs two of them.
            let is_known = self.what.iter().all(|what| {
                let needs_two = *what == What::Cpu || what.is_traffic();
                !needs_two || self.now.contains_key(what)
            });
            let wait = if is_known {
                self.every
            } else {
                Duration::from_millis(500)
            };
            self.due = Some(now.boot + wait);
        }
        if self.rows {
            self.draw_rows(pen);
            return;
        }
        self.draw_one(pen, self.what[self.open]);
        let Some(turn) = &self.turn else {
            return;
        };
        let part = now.boot.saturating_sub(turn.at).as_secs_f32() / change::TIME.as_secs_f32();
        if part >= 1.0 || self.change == ChangeKind::None {
            self.turn = None;
            return;
        }
        let mut old = Pen::new(pen.width as u32, pen.height as u32).dressed(pen.dress.clone());
        (old.units, old.passed) = (pen.units, pen.passed);
        self.draw_one(&mut old, self.what[turn.from]);
        let new = std::mem::take(&mut pen.drawing);
        let whole = (pen.width, pen.height);
        pen.drawing = change::between(old.finish(), new, self.change, turn.back, part, whole);
        pen.wake(change::FRAME);
    }

    fn next(&self, now: Now, shown: bool) -> Option<SystemTime> {
        if !shown {
            return None;
        }
        let due = self.due.into_iter().chain(self.next_turn()).min()?;
        Some(now.wall + due.saturating_sub(now.boot))
    }
}

impl Monitor {
    fn draw_one(&self, pen: &mut Pen, what: What) {
        let reading = self.reading(what, pen.units);
        let color = reading.color();
        let (name, icon) = (what.name(), what.icon());
        if pen.dress.progress != Progress::Bar {
            pen.level(&Level {
                icon,
                name,
                value: &reading.value,
                unit: &reading.unit,
                part: reading.part,
                color,
                ..Level::default()
            });
            return;
        }
        let shows = pen.dress.shows;
        if pen.height >= 110.0 {
            let tone = pen.dress.tone(color);
            pen.ring(area(10.0, 10.0, 100.0, 100.0), reading.part, 9.0, &tone);
            let line = area(
                20.0,
                if shows == Shows::Both { 44.0 } else { 38.0 },
                80.0,
                34.0,
            );
            let letters = f32::min(
                25.0,
                25.0 * 78.0 / dress::figure_width(&reading.value, &reading.unit, 25.0),
            );
            let style = size(letters).center();
            pen.figure(line, &reading.value, &reading.unit, style);
            match shows {
                Shows::Both => pen.symbol(area(49.0, 23.0, 22.0, 22.0), icon, MUTED),
                Shows::Icon => pen.symbol(area(46.0, 76.0, 28.0, 28.0), icon, MUTED),
                Shows::Text => {}
            }
            if shows != Shows::Icon {
                // The ring gets narrower towards its end.
                let line = area(29.0, 72.0, 62.0, 20.0);
                pen.name(line, name, size(14.0).center().color(MUTED));
            }
            return;
        }
        let edge = if pen.width < 160.0 { 8.0 } else { 14.0 };
        let wide = pen.width >= 300.0;
        let text = if wide {
            f32::min(pen.width * 0.32, 190.0)
        } else {
            pen.width - 2.0 * edge
        };
        if wide {
            let mut left = edge;
            if shows != Shows::Text {
                pen.symbol(area(edge, 16.0, 22.0, 22.0), icon, MUTED);
                left += 30.0;
            }
            if shows != Shows::Icon {
                let line = area(left, 15.0, edge + text - left, 24.0);
                pen.name(line, name, size(16.0).color(MUTED));
            }
            let line = area(edge, 44.0, text, 40.0);
            let letters = 34.0 * text / dress::figure_width(&reading.value, &reading.unit, 34.0);
            pen.figure(line, &reading.value, &reading.unit, size(letters.min(34.0)));
        } else {
            let small = pen.width < 160.0;
            if small && shows == Shows::Text {
                let line = area(edge, 6.0, text, 18.0);
                pen.name(line, name, size(13.0).center().color(MUTED));
                let line = area(edge, 24.0, text, 24.0);
                let style = size(17.0).center();
                pen.figure(line, &reading.value, &reading.unit, style);
                self.chart(pen, what, area(edge, 52.0, text, 40.0));
                return;
            }
            let width = dress::figure_width(&reading.value, &reading.unit, 20.0);
            let line = area(edge, 10.0, text, 26.0);
            // There is room for one of the two.
            let has_icon = shows == Shows::Icon || shows == Shows::Both;
            let has_name = shows == Shows::Text || shows == Shows::Both && !small;
            let mut left = edge;
            let mut room = text - width - 8.0;
            let letters = if room < 20.0 { 15.0 } else { 20.0 };
            if letters < 20.0 {
                let width = dress::figure_width(&reading.value, &reading.unit, letters);
                room = text - width - 6.0;
            }
            pen.figure(line, &reading.value, &reading.unit, size(letters).right());
            if has_icon && room >= 14.0 {
                let side = f32::min(20.0, room);
                pen.symbol(area(edge, 23.0 - side / 2.0, side, side), icon, MUTED);
                left += side + 7.0;
                room -= side + 7.0;
            }
            if has_name && room > 16.0 {
                let line = area(left, 10.0, room, 26.0);
                pen.name(line, name, size(15.0).color(MUTED));
            }
        }
        let chart = if wide {
            let left = edge + text + 14.0;
            area(left, 14.0, pen.width - left - edge, 72.0)
        } else {
            area(edge, 42.0, pen.width - 2.0 * edge, 48.0)
        };
        self.chart(pen, what, chart);
    }

    /// The last readings, the newest on the right.
    fn chart(&self, pen: &mut Pen, what: What, at: Area) {
        // Not too thin to see, and not wider than the time that is known.
        let count = ((at.width / 6.0) as usize).clamp(8, HISTORY);
        let step = at.width / count as f32;
        let none = VecDeque::new();
        let history = self.history.get(&what).unwrap_or(&none);
        for place in 0..count {
            let back = count - 1 - place;
            let index = history.len().checked_sub(back + 1);
            let part = index.map(|index| self.part(what, history[index]).clamp(0.0, 1.0));
            let height = (at.height * part.unwrap_or(0.0)).round().max(3.0);
            let bar = area(
                at.x + place as f32 * step,
                at.y + at.height - height,
                step - 2.0,
                height,
            );
            let color = match part {
                None => TRACK.into(),
                Some(_) if what.is_traffic() => pen.dress.tone(ACCENT),
                Some(part) => pen.dress.tone(color(part)),
            };
            pen.fill(bar, &color, 1.5);
        }
    }

    /// The names of the three do not fit everywhere, so only their icons say what they are.
    fn draw_rows(&self, pen: &mut Pen) {
        // One title or icon cannot stand for three.
        pen.drawing.has_look = true;
        let readings = ROWS.map(|what| self.reading(what, pen.units));
        let bar = |pen: &mut Pen, at: Area, reading: &Reading| {
            let color = pen.dress.tone(reading.color());
            pen.bar(at, reading.part, &color);
        };
        if pen.height >= 110.0 {
            for (row, reading) in readings.iter().enumerate() {
                let y = 9.0 + row as f32 * 36.0;
                pen.icon(area(10.0, y, 20.0, 20.0), reading.what.icon(), MUTED);
                let line = area(36.0, y - 2.0, 74.0, 24.0);
                pen.figure(line, &reading.value, &reading.unit, size(18.0).right());
                bar(pen, area(10.0, y + 23.0, 100.0, 5.0), reading);
            }
            return;
        }
        let edge = if pen.width < 160.0 { 6.0 } else { 14.0 };
        if pen.width < 340.0 {
            let letters = if pen.width < 160.0 { 13.0 } else { 17.0 };
            let value = dress::figure_width("100", if self.unit { "°C" } else { "" }, letters);
            for (row, reading) in readings.iter().enumerate() {
                let y = 9.0 + row as f32 * 29.0;
                pen.icon(area(edge, y + 2.0, 20.0, 20.0), reading.what.icon(), MUTED);
                let left = edge + 28.0;
                let width = pen.width - edge - value - 8.0 - left;
                bar(pen, area(left, y + 8.0, width, 8.0), reading);
                let line = area(pen.width - edge - value, y, value, 24.0);
                pen.figure(line, &reading.value, &reading.unit, size(letters).right());
            }
            return;
        }
        let gap = 24.0;
        let column = (pen.width - 2.0 * edge - 2.0 * gap) / 3.0;
        for (place, reading) in readings.iter().enumerate() {
            let x = edge + place as f32 * (column + gap);
            pen.icon(area(x, 18.0, 24.0, 24.0), reading.what.icon(), MUTED);
            let line = area(x + 32.0, 16.0, column - 32.0, 28.0);
            if column > 170.0 {
                pen.text(line, reading.what.name(), size(17.0).color(MUTED));
            }
            let style = size(22.0).right().color(TEXT);
            pen.figure(line, &reading.value, &reading.unit, style);
            bar(pen, area(x, 58.0, column, 12.0), reading);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dress::Dress;
    use crate::pen::tests::{check, save};
    use serde_json::json;
    use usrdeck_core::model::Look;

    #[test]
    fn the_files_of_the_kernel() {
        let first = cpu_times("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 1 1").unwrap();
        let second = cpu_times("cpu  175 0 125 800 100 0 0 0 0 0\n").unwrap();
        assert_eq!(first, (200, 1000));
        assert_eq!(load(first, second), Some(0.5));
        assert_eq!(load(first, first), None);
        assert_eq!(cpu_times("nothing"), None);
        let info = "MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    250 kB\n";
        assert_eq!(memory(info), Some((768_000.0, 1_024_000.0)));
        assert_eq!(memory(""), None);
        let table = "Inter-|   Receive  |  Transmit\n face |bytes packets|bytes\n\
            lo: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0\n\
            eth0: 100 1 0 0 0 0 0 0 30 1 0 0 0 0 0 0\n wlan0: 7 1 0 0 0 0 0 0 2 1\n";
        assert_eq!(traffic(table, |name| name != "lo"), (107, 32));
    }

    #[test]
    fn sizes_have_a_fitting_unit() {
        let write = |value: f32, data| {
            let units = Units {
                data,
                ..Units::default()
            };
            let (value, unit) = bytes(value, units);
            format!("{value} {unit}")
        };
        assert_eq!(write(12_300_000_000.0, Data::Gb), "12 GB");
        assert_eq!(write(1_610_612_736.0, Data::Gib), "1.5 GiB");
        assert_eq!(write(999_600.0, Data::Gb), "1.0 MB");
        assert_eq!(write(0.0, Data::Gb), "0 B");
    }

    /// With the most that each value can be, so it takes the most room.
    fn filled(settings: &Value) -> Monitor {
        let mut monitor = Monitor::new();
        monitor.settings(settings);
        monitor.memory = 1.1e12;
        monitor.vram = 1.1e11;
        for (what, value) in [
            (What::Cpu, 1.0),
            (What::Memory, 1.0),
            (What::Used, 1.05e12),
            (What::Heat, 101.0),
            (What::Gpu, 1.0),
            (What::Vram, 1.0),
            (What::VramUsed, 1.05e11),
            (What::GpuHeat, 101.0),
            (What::Download, 900.0e6),
            (What::Upload, 1.2e3),
        ] {
            monitor.now.insert(what, value);
            let history = (0..HISTORY).map(|step| value * step as f32 / HISTORY as f32);
            monitor.history.insert(what, history.collect());
        }
        monitor
    }

    #[test]
    fn every_view_fits() {
        let what = [
            "cpu",
            "used",
            "temperature",
            "gpu",
            "vram-used",
            "gpu-temperature",
            "download",
            "all",
        ];
        for what in what {
            for progress in ["bar", "pie", "background"] {
                for label in ["both", "icon", "text"] {
                    for own in [false, true] {
                        let settings = json!({"what": what, "progress": progress, "label": label});
                        let look = Look {
                            title: own.then(|| "My own long name".into()),
                            icon: own.then(|| "ph-bold:heart".into()),
                            ..Look::default()
                        };
                        let mut monitor = filled(&settings);
                        for (width, height) in [
                            (120, 120),
                            (100, 100),
                            (200, 100),
                            (300, 100),
                            (400, 100),
                            (800, 100),
                        ] {
                            let dress = Dress::new(&settings, &look);
                            let mut pen = Pen::new(width, height).dressed(dress);
                            monitor.draw(&mut pen, Now::get());
                            let drawing = pen.finish();
                            check(&drawing, width, height);
                            let text = format!("{drawing:?}");
                            if own && what != "all" {
                                assert_eq!(text.contains("ph-bold:heart"), text.contains("Icon"));
                                assert!(!text.contains("CPU") && !text.contains("\"Heat"));
                                assert!(!text.contains("GPU") && !text.contains("VRAM"));
                            }
                            let file = format!("monitor-{what}-{progress}-{label}-{own}");
                            save(&drawing, &file, width, height);
                        }
                    }
                }
            }
        }
    }

    fn at(seconds: f64) -> Now {
        let boot = Duration::from_secs_f64(1000.0 + seconds);
        Now {
            wall: SystemTime::UNIX_EPOCH + boot,
            boot,
        }
    }

    #[test]
    fn several_take_turns() {
        let settings = json!({
            "what": "turns", "turn-temperature": true, "seconds": 10, "change": "slide-left",
        });
        let mut monitor = filled(&settings);
        assert_eq!(monitor.what, [What::Cpu, What::Memory, What::Heat]);
        monitor.since = at(0.0).boot;
        assert_eq!(monitor.next_turn(), Some(at(10.0).boot));
        monitor.step(1, at(3.0));
        assert_eq!(monitor.open, 1);
        // The time starts anew after a press.
        assert_eq!(monitor.next_turn(), Some(at(13.0).boot));
        monitor.step(-2, at(4.0));
        assert_eq!(monitor.open, 2);

        let mut picture = |now: Now| {
            let mut pen = Pen::new(200, 100);
            monitor.draw(&mut pen, now);
            (pen.next, format!("{:?}", pen.finish()))
        };
        let (next, both) = picture(at(4.1));
        assert!(next.is_some() && both.contains("memory") && both.contains("thermometer"));
        let (next, one) = picture(at(4.4));
        assert!(next.is_none() && !one.contains("memory") && one.contains("thermometer"));

        monitor.settings(&json!({"what": "turns", "seconds": 0}));
        assert_eq!(monitor.next_turn(), None);
        // One value is as before: a press does nothing.
        monitor.settings(&json!({"what": "memory"}));
        monitor.step(1, at(5.0));
        assert!(monitor.turn.is_none() && monitor.next_turn().is_none());
    }

    #[test]
    fn only_what_is_shown_is_read() {
        let mut monitor = Monitor::new();
        monitor.settings(&json!({"what": "memory"}));
        assert!(monitor.times.is_none() && monitor.traffic.is_none() && monitor.sensor.is_none());
        assert!(monitor.gpu.is_none());
        assert!(monitor.now.contains_key(&What::Memory));
    }

    #[test]
    fn units_can_change() {
        let mut monitor = filled(&json!({"what": "temperature"}));
        let read = |monitor: &Monitor, temperature| {
            let units = Units {
                temperature,
                ..Units::default()
            };
            let reading = monitor.reading(What::Heat, units);
            (reading.value, reading.unit)
        };
        assert_eq!(
            read(&monitor, Temperature::Celsius),
            ("101".into(), "°C".into())
        );
        assert_eq!(
            read(&monitor, Temperature::Fahrenheit),
            ("214".into(), "°F".into())
        );
        monitor.unit = false;
        assert_eq!(
            read(&monitor, Temperature::Celsius),
            ("101".into(), String::new())
        );
    }
}
