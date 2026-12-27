// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The panic hook belongs to the whole process, so this test is alone in its file.

use std::{env, fs, thread};

use usrdeck_core::crash;

fn crash(text: &'static str) {
    let work = thread::Builder::new().name("worker".into());
    let work = work.spawn(move || panic!("{text}")).unwrap();
    assert!(work.join().is_err());
}

#[test]
fn a_crash_leaves_one_report() {
    let home = env::temp_dir().join(format!("usrdeck-crash-{}", std::process::id()));
    // SAFETY: the only test of this file has started no thread yet.
    unsafe { env::set_var("USRDECK_HOME", &home) };
    crash::catch("usrdeckd", "1.0.0-r");
    assert!(crash::reports().is_empty());
    crash::remember(&[("Theme", "dark".into())]);
    crash("first");
    // The daemon starts an action again, which then crashes at the same place.
    crash("second");
    let reports = crash::reports();
    assert_eq!(reports.len(), 1);
    let text = fs::read_to_string(&reports[0]).unwrap();
    for part in [
        "first",
        "Thread: worker",
        "usrdeckd: 1-r",
        "System: ",
        "Theme: dark",
    ] {
        assert!(text.contains(part), "no {part} in {text}");
    }
    assert!(thread::spawn(|| panic!("elsewhere")).join().is_err());
    assert_eq!(crash::reports().len(), 2);
    fs::remove_dir_all(home).unwrap();
}
