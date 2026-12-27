<!-- SPDX-FileCopyrightText: 2026 Arne K. -->
<!-- SPDX-License-Identifier: EUPL-1.2 -->

# Changed crates

`gpui_platform_linux` is version 0.3.0 from crates.io with two small changes, [gpui_platform_linux.patch](gpui_platform_linux.patch).

On Wayland the program repeats a held key itself until it is released. When that release got lost, the repeats never ended. GPUI ignores the mouse after every key, so clicks did nothing and focus rings flashed until another key was pressed or the window lost the keyboard. Now a click ends the repeats, and so does moving the mouse when the key has been down for more than two seconds.

A window can only come to the front with a token that the compositor gave to the program the user just used. GPUI takes such a token only at its start. With `raise_with` it also takes one later, so a second start of usrdeck or the tray can raise the window that is already open. The next `activate` uses it once.

To update it, copy the new version here without its `Cargo.lock`, `Cargo.toml.orig` and hidden files, apply the patch, and change the version in `Cargo.toml` if needed. When GPUI does this itself, this folder and `[patch.crates-io]` in `Cargo.toml` can go.
