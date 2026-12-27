// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Processor, memory and temperature, from the files of the kernel.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use usrdeck_core::action::ActionInfo;

use super::{Action, Context, Now};
use crate::fields;
use crate::pen::{ACCENT, DANGER, MUTED, Pen, TEXT, TRACK, YELLOW, area, size};
use crate::worker::{number, text};

const HISTORY: usize = 40;

pub fn info() -> ActionInfo {
    let what = [
        ("cpu", "Processor"),
        ("memory", "Memory"),
        ("temperature", "Temperature of the processor"),
        ("all", "All of them"),
    ];
    fields::action(
        "builtin/monitor",
        "System monitor",
        "System",
        "cpu",
        fields::PICTURES,
        "How busy and how warm the computer is",
        vec![
            fields::choice("what", "Show", &what),
            fields::number("every", "Seconds between two readings", 2, (1, 60, 1)),
        ],
    )
}

/// Busy and all time of the processor since the start.
type Times = (u64, u64);

pub struct Monitor {
    what: String,
    every: Duration,
    due: Option<Duration>,
    times: Option<Times>,
    /// None when the computer does not tell it.
    cpu: Option<f32>,
    memory: Option<f32>,
    temperature: Option<f32>,
    sensor: Option<PathBuf>,
    history: VecDeque<f32>,
}

struct Reading<'a> {
    name: &'a str,
    icon: &'a str,
    value: String,
    part: f32,
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            what: String::new(),
            every: Duration::from_secs(2),
            due: None,
            times: None,
            cpu: None,
            memory: None,
            temperature: None,
            sensor: None,
            history: VecDeque::new(),
        }
    }

    fn read(&mut self) {
        let file = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        if let Some(times) = cpu_times(&file("/proc/stat")) {
            self.cpu = self.times.and_then(|before| load(before, times));
            self.times = Some(times);
        }
        self.memory = memory(&file("/proc/meminfo"));
        self.temperature = self.sensor.as_ref().and_then(|sensor| {
            let value: f32 = std::fs::read_to_string(sensor).ok()?.trim().parse().ok()?;
            Some(value / 1000.0)
        });
        let now = match self.what.as_str() {
            "memory" => self.memory,
            "temperature" => self.temperature.map(warmth),
            _ => self.cpu,
        };
        self.history.extend(now);
        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    fn reading(&self, what: &str) -> Reading<'static> {
        let percent = |part: Option<f32>| match part {
            Some(part) => format!("{:.0}%", part * 100.0),
            None => "-".into(),
        };
        match what {
            "memory" => Reading {
                name: "Memory",
                icon: "memory",
                value: percent(self.memory),
                part: self.memory.unwrap_or(0.0),
            },
            "temperature" => Reading {
                name: "Heat",
                icon: "thermometer-simple",
                value: match self.temperature {
                    Some(degrees) => format!("{degrees:.0}°"),
                    None => "-".into(),
                },
                part: self.temperature.map_or(0.0, warmth),
            },
            _ => Reading {
                name: "CPU",
                icon: "cpu",
                value: percent(self.cpu),
                part: self.cpu.unwrap_or(0.0),
            },
        }
    }
}

const ALL: [&str; 3] = ["cpu", "memory", "temperature"];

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

fn memory(info: &str) -> Option<f32> {
    let get = |name: &str| {
        let mut lines = info.lines();
        let line = lines.find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<f32>().ok()
    };
    let all = get("MemTotal:").filter(|all| *all > 0.0)?;
    Some(1.0 - get("MemAvailable:")? / all)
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
        if what != self.what {
            self.what = what.into();
            self.history.clear();
        }
        let every = number(settings, "every", 2.0).clamp(1.0, 60.0);
        self.every = Duration::from_secs_f64(every);
        self.sensor = find_sensor(Path::new("/sys/class/hwmon"));
        self.due = None;
        self.read();
    }

    fn tick(&mut self, cx: &Context) {
        if self.due.is_some_and(|due| cx.now.boot >= due) {
            self.due = None;
            self.read();
        }
    }

    fn draw(&mut self, pen: &mut Pen, now: Now) {
        if self.due.is_none() {
            // Soon after the first reading, because the load needs two of them.
            let wait = if self.cpu.is_some() {
                self.every
            } else {
                Duration::from_millis(500)
            };
            self.due = Some(now.boot + wait);
        }
        if self.what == "all" {
            self.draw_all(pen);
            return;
        }
        let reading = self.reading(&self.what);
        let color = color(reading.part);
        if pen.height >= 110.0 {
            pen.ring(area(10.0, 10.0, 100.0, 100.0), reading.part, 9.0, color);
            let line = area(20.0, 38.0, 80.0, 34.0);
            pen.text(line, reading.value, size(25.0).digits().center());
            pen.text(
                area(24.0, 78.0, 72.0, 20.0),
                reading.name,
                size(14.0).center().color(MUTED),
            );
            return;
        }
        let edge = if pen.width < 160.0 { 8.0 } else { 14.0 };
        let wide = pen.width >= 300.0;
        let text = if wide {
            f32::min(pen.width * 0.32, 190.0)
        } else {
            pen.width - 2.0 * edge
        };
        let large = if wide { 34.0 } else { 20.0 };
        if wide {
            pen.icon(area(edge, 16.0, 22.0, 22.0), reading.icon, MUTED);
            let line = area(edge + 30.0, 16.0, text - 30.0, 22.0);
            pen.text(line, reading.name, size(16.0).color(MUTED));
            let line = area(edge, 44.0, text, 40.0);
            pen.text(line, reading.value, size(large).digits());
        } else {
            let line = area(edge, 10.0, text, 26.0);
            pen.text(line, reading.value, size(large).digits().right());
            let name = area(edge, 10.0, text - 56.0, 26.0);
            if name.width > 40.0 {
                pen.text(name, reading.name, size(16.0).color(MUTED));
            } else {
                pen.icon(area(edge, 13.0, 20.0, 20.0), reading.icon, MUTED);
            }
        }
        let chart = if wide {
            let left = edge + text + 14.0;
            area(left, 14.0, pen.width - left - edge, 72.0)
        } else {
            area(edge, 42.0, pen.width - 2.0 * edge, 48.0)
        };
        self.chart(pen, chart);
    }

    fn next(&self, now: Now, _shown: bool) -> Option<SystemTime> {
        let due = self.due?;
        Some(now.wall + due.saturating_sub(now.boot))
    }
}

impl Monitor {
    /// The last readings, the newest on the right.
    fn chart(&self, pen: &mut Pen, at: usrdeck_core::draw::Area) {
        // Not too thin to see, and not wider than the time that is known.
        let count = ((at.width / 6.0) as usize).clamp(8, HISTORY);
        let step = at.width / count as f32;
        for place in 0..count {
            let back = count - 1 - place;
            let index = self.history.len().checked_sub(back + 1);
            let part = index.map(|index| self.history[index]);
            let height = (at.height * part.unwrap_or(0.0)).round().max(3.0);
            let bar = area(
                at.x + place as f32 * step,
                at.y + at.height - height,
                step - 2.0,
                height,
            );
            pen.fill(bar, part.map_or(TRACK, color), 1.5);
        }
    }

    fn draw_all(&self, pen: &mut Pen) {
        let readings = ALL.map(|what| self.reading(what));
        if pen.height >= 110.0 {
            for (row, reading) in readings.iter().enumerate() {
                let y = 9.0 + row as f32 * 36.0;
                pen.icon(area(10.0, y, 20.0, 20.0), reading.icon, MUTED);
                let line = area(36.0, y - 2.0, 74.0, 24.0);
                pen.text(line, &*reading.value, size(18.0).digits().right());
                pen.bar(
                    area(10.0, y + 23.0, 100.0, 5.0),
                    reading.part,
                    color(reading.part),
                );
            }
            return;
        }
        let edge = if pen.width < 160.0 { 6.0 } else { 14.0 };
        if pen.width < 340.0 {
            for (row, reading) in readings.iter().enumerate() {
                let y = 9.0 + row as f32 * 29.0;
                pen.icon(area(edge, y + 2.0, 20.0, 20.0), reading.icon, MUTED);
                let value = if pen.width < 160.0 { 40.0 } else { 52.0 };
                let letters = if pen.width < 160.0 { 13.0 } else { 17.0 };
                let left = edge + 28.0;
                let bar = pen.width - edge - value - 8.0 - left;
                pen.bar(
                    area(left, y + 8.0, bar, 8.0),
                    reading.part,
                    color(reading.part),
                );
                let line = area(pen.width - edge - value, y, value, 24.0);
                pen.text(line, &*reading.value, size(letters).digits().right());
            }
            return;
        }
        let gap = 24.0;
        let column = (pen.width - 2.0 * edge - 2.0 * gap) / 3.0;
        for (place, reading) in readings.iter().enumerate() {
            let x = edge + place as f32 * (column + gap);
            pen.icon(area(x, 18.0, 24.0, 24.0), reading.icon, MUTED);
            let line = area(x + 32.0, 16.0, column - 32.0, 28.0);
            if column > 170.0 {
                pen.text(line, reading.name, size(17.0).color(MUTED));
            }
            pen.text(
                line,
                &*reading.value,
                size(22.0).digits().right().color(TEXT),
            );
            pen.bar(
                area(x, 58.0, column, 12.0),
                reading.part,
                color(reading.part),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pen::tests::{check, save};

    #[test]
    fn the_files_of_the_kernel() {
        let first = cpu_times("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 1 1").unwrap();
        let second = cpu_times("cpu  175 0 125 800 100 0 0 0 0 0\n").unwrap();
        assert_eq!(first, (200, 1000));
        assert_eq!(load(first, second), Some(0.5));
        assert_eq!(load(first, first), None);
        assert_eq!(cpu_times("nothing"), None);
        let info = "MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    250 kB\n";
        assert_eq!(memory(info), Some(0.75));
        assert_eq!(memory(""), None);
    }

    #[test]
    fn every_view_fits() {
        for what in ["cpu", "memory", "temperature", "all"] {
            let mut monitor = Monitor::new();
            monitor.what = what.into();
            (monitor.cpu, monitor.memory) = (Some(1.0), Some(1.0));
            monitor.temperature = Some(101.0);
            monitor.history = (0..60).map(|step| step as f32 / 60.0).collect();
            for (width, height) in [
                (120, 120),
                (100, 100),
                (200, 100),
                (300, 100),
                (400, 100),
                (800, 100),
            ] {
                let mut pen = Pen::new(width, height);
                monitor.draw(&mut pen, Now::get());
                let drawing = pen.finish();
                check(&drawing, width, height);
                save(&drawing, &format!("monitor-{what}"), width, height);
            }
        }
    }
}
