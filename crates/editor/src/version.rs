// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Versions as people write them, see docs/versions.md.

/// Cargo needs three numbers, people do not: `13.0.0-rw` is `13-rw`, `13.1.0-rw` is `13.1-rw`.
pub fn version(cargo: &str) -> String {
    let (numbers, letters) = cargo.split_once('-').unwrap_or((cargo, ""));
    let number = numbers.strip_suffix(".0").unwrap_or(numbers);
    let number = number.strip_suffix(".0").unwrap_or(number);
    if letters.is_empty() {
        number.into()
    } else {
        format!("{number}-{letters}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_only_cargo_needs() {
        assert_eq!(version("1.0.0-r"), "1-r");
        assert_eq!(version("13.0.0-rw"), "13-rw");
        assert_eq!(version("13.1.0-rw"), "13.1-rw");
        assert_eq!(version("13.10.0-rwx"), "13.10-rwx");
        assert_eq!(version("20.0.0-rwx"), "20-rwx");
        // As it is already written by a daemon of another version.
        assert_eq!(version("13-rw"), "13-rw");
    }
}
