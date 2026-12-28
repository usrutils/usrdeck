// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A crash outside of Rust leaves a report as well. The test starts itself again to crash.
#![cfg(windows)]

use std::process::Command;
use std::{env, fs, thread};

use usrdeck_core::crash;

const CHILD: &str = "USRDECK_TEST_CRASH";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
}

#[inline(never)]
fn overflow(depth: u64) -> u64 {
    let room = std::hint::black_box([depth; 100]);
    if depth == u64::MAX {
        0
    } else {
        overflow(depth + 1) + room[7]
    }
}

fn crash_as(how: &str) {
    crash::catch("usrdeck-web", "1.0.0-r");
    crash::remember(&[("Theme", "dark".into())]);
    // A panic that somebody handles is no such crash.
    assert!(thread::spawn(|| panic!("handled")).join().is_err());
    let how = how.to_owned();
    let work = thread::Builder::new().name("worker".into());
    let work = work.spawn(move || match how.as_str() {
        // SAFETY: crashing is what it is for.
        "read" => unsafe { std::arch::asm!("mov rax, [rax]", inout("rax") 0x10_usize => _) },
        "stack" => assert_ne!(overflow(0), 1),
        // SAFETY: there are no arguments.
        _ => unsafe { RaiseException(0xe000_1234, 1, 0, std::ptr::null()) },
    });
    work.unwrap().join().unwrap();
}

#[test]
fn a_native_crash_leaves_a_report() {
    if let Ok(how) = env::var(CHILD) {
        return crash_as(&how);
    }
    let home = env::temp_dir().join(format!("usrdeck-native-{}", std::process::id()));
    // SAFETY: the only test of this file has started no thread yet.
    unsafe { env::set_var("USRDECK_HOME", &home) };
    let program = env::current_exe().unwrap();
    let program = program.file_name().unwrap().to_str().unwrap();
    for (how, code) in [
        ("read", 0xc000_0005_u32),
        ("stack", 0xc000_00fd),
        ("raise", 0xe000_1234),
    ] {
        let child = Command::new(env::current_exe().unwrap())
            .args(["--nocapture", "--exact", "a_native_crash_leaves_a_report"])
            .env(CHILD, how)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stderr);
        assert_eq!(child.status.code(), Some(code as i32), "{how}: {said}");
        let reports = crash::reports();
        assert_eq!(reports.len(), 2, "{how}: {said}");
        let mut texts = reports.iter().map(|path| fs::read_to_string(path).unwrap());
        let text = texts.next_back().unwrap();
        for part in [
            &format!("crashed with code {code:#010x} at "),
            "Thread: worker",
            "usrdeck-web: 1-r",
            "Theme: dark",
            "\n   0: ",
            "\n   3: ",
            program,
        ] {
            assert!(text.contains(part), "{how}: no {part} in {text}");
        }
        if how == "read" {
            assert!(text.contains(", reading 0x10"), "{text}");
        }
        println!("{text}");
        fs::remove_dir_all(crash::folder()).unwrap();
    }
    fs::remove_dir_all(home).unwrap();
}
