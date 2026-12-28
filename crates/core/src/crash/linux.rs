// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::{env, fs};

use super::Facts;

pub fn facts() -> Facts {
    let mut facts = Vec::new();
    let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="));
    facts.push(("System", name.unwrap_or("Linux").trim_matches('"').into()));
    if let Ok(kernel) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        let kernel = format!("{}, {}", kernel.trim(), env::consts::ARCH);
        facts.push(("Kernel", kernel));
    }
    let desktop: Vec<_> = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"]
        .into_iter()
        .filter_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
        .collect();
    if !desktop.is_empty() {
        facts.push(("Desktop", desktop.join(", ")));
    }
    facts
}
