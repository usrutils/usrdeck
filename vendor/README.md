<!-- SPDX-FileCopyrightText: 2026 Arne K. -->
<!-- SPDX-License-Identifier: EUPL-1.2 -->

# Changed crates

`gpui_platform_linux` is version 0.3.0 from crates.io with one small change, [gpui_platform_linux.patch](gpui_platform_linux.patch).

On Wayland the program repeats a held key itself until it is released. When that release got lost, the repeats never ended. GPUI ignores the mouse after every key, so clicks did nothing and focus rings flashed until another key was pressed or the window lost the keyboard. Now a click ends the repeats, and so does moving the mouse when the key has been down for more than two seconds.

To update it, copy the new version here without its `Cargo.lock`, `Cargo.toml.orig` and hidden files, apply the patch, and change the version in `Cargo.toml` if needed. When GPUI does this itself, this folder and `[patch.crates-io]` in `Cargo.toml` can go.
