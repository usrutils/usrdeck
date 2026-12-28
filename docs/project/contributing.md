<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Build and contribute

## Build

You need Linux or Windows, the current stable [Rust](https://rustup.rs) and what [Install](../guide/install.md#build-it-from-source) lists. On Windows, add `--exclude usrdeck-web` to every command with `--workspace`.

```sh
git clone https://github.com/usrutils/usrdeck
cd usrdeck
cargo build --workspace
```

The first build compiles GPUI and takes a while. The libraries are compiled with optimization in debug builds too, because GPUI is slow without it.

## Try it without a deck

`usrdeckd` can use a deck in memory. With `USRDECK_HOME` it leaves your own profiles alone:

```sh
export USRDECK_HOME=/tmp/usrdeck
cargo run -p usrdeckd -- --simulate
```

In a second terminal with the same variable, `cargo run -p usrdeck` opens the window and `cargo run -p usrdeckctl -- press 1` presses a key. HTML widgets need `cargo build -p usrdeck-web` first.

## Where things are

| Folder | |
|---|---|
| `crates/core` | Profiles, plugin messages, drawings and the socket. All other parts use it |
| `crates/render` | Turns drawings into pixels, and reads icon packs |
| `crates/device` | The deck over USB, and a simulated one |
| `crates/daemon` | `usrdeckd`, which runs in the background |
| `crates/builtin` | The actions that come with usrdeck |
| `crates/discord` | The Discord plugin that comes with usrdeck |
| `crates/weather` | The Weather plugin that comes with usrdeck |
| `crates/plugins` | Plugins and widgets |
| `crates/web` | `usrdeck-web`, which shows HTML: with WebKitGTK on Linux, and with WebView2 on Windows, where it has only the settings pages of plugins |
| `crates/convert` | Import and export |
| `crates/pictures` | Copies of the user's pictures, and adding icon packs |
| `crates/editor` | `usrdeck`, the window |
| `crates/ctl` | `usrdeckctl` |

Before you send a change:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

## HTML on Windows

On Windows there are no HTML widgets, because WebView2 has no documented way to draw a page without a window. If you want to work on it, this is what its documentation says:

- WebView2 can be hosted in a window, in a visual of a window, or in a visual of the program. All three need a window as the parent.
- When the page is set to be not visible, it is not drawn at all.
- A page in a visual together with the screen capture of Windows could work. Nothing promises it, and nobody has tried it here.

## Send a change

Open an [issue](https://github.com/usrutils/usrdeck/issues) first if the change is large. Commits need a sign-off:

```sh
git commit -s
```

With it you confirm the [Developer Certificate of Origin](https://developercertificate.org): the work is yours, or you have the right to pass it on.

Do not copy code or pictures from Elgato, or from projects under the GPL such as OpenDeck. usrdeck has another license.

Every file says who owns it and which license it has, in the way of [REUSE](https://reuse.software).

## This website

It is made with [Zensical](https://zensical.org). The pages are Markdown files in `docs/`, and the first page is `overrides/home.html`.

```sh
python3 -m venv .venv
.venv/bin/pip install zensical
.venv/bin/zensical serve
```
