<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/usrdeck-lockup-on-dark.svg">
    <img alt="usrdeck" src="assets/logo/usrdeck-lockup-on-light.svg" width="370">
  </picture>
</p>

<p align="center">Editor and daemon for stream controllers on Linux and Windows.</p>

<p align="center">
  <a href="https://deck.usrutils.org">Website</a> ·
  <a href="https://github.com/usrutils/usrdeck/releases">Downloads</a> ·
  <a href="https://deck.usrutils.org/guide/first-steps/">First steps</a> ·
  <a href="https://deck.usrutils.org/customize/plugins/">Plugins</a>
</p>

usrdeck treats the touch strip as one screen. A widget can be anywhere on it, as wide as you like, and linked to one dial or several. A small daemon runs the deck in the background, and the window is only there when you want to change something.

## Install

On Linux:

```sh
curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
```

**Or download a file** from the [newest release](https://github.com/usrutils/usrdeck/releases): `.deb` for Debian and Ubuntu, `.rpm` for Fedora, `.tar.gz` for the rest.

**On Windows** 10 and 11, download the `setup.exe` from there. It is not signed, so Windows asks before it starts. This version is new. [What is different on Windows](https://deck.usrutils.org/guide/linux-and-windows/)

On Linux, your user needs the right to open the deck. The packages take care of that, and the script asks before it does it with `sudo`. [More about installing](https://deck.usrutils.org/guide/install/)

[Which devices work](https://deck.usrutils.org/guide/decks/) says what is tested and what should work.

## What it does

- **Touch strip:** widgets of any width at any place, with their dials
- **Actions:** clocks, timers, shortcuts, text, commands, volume, system monitor, pages and profiles
- **Music and sound:** Spotify, Tidal and other players, the mixer [OpenXLR](https://github.com/emaspa/openxlr), and mute and volumes in Discord
- **Weather:** now, the next hours and the next days, from [Open-Meteo](https://open-meteo.com/)
- **Icons:** 17 families in one search, and your own SVG and PNG files
- **Plugins:** programs in any language that read and write lines of JSON
- **HTML widgets:** pages in HTML, CSS and JavaScript, on a key or the strip
- **Plugins you already have:** many made for other apps work, as long as they are not protected
- **Import and export:** profiles of other apps, in both directions
- **Scripts:** `usrdeckctl` switches profiles, presses keys and prints JSON
- **No telemetry:** no account, no check for updates, no ads

## Documentation

| | |
|---|---|
| [First steps](https://deck.usrutils.org/guide/first-steps/) | The window and the most important keys |
| [Touch strip and dials](https://deck.usrutils.org/guide/touch-strip/) | Place widgets and link dials |
| [Import and export](https://deck.usrutils.org/guide/import-and-export/) | Profiles from other programs |
| [Icon packs](https://deck.usrutils.org/customize/icon-packs/) | What is included, and how to add your own |
| [Plugin browser](https://deck.usrutils.org/customize/plugin-browser/) | Find and install plugins, widgets and icon packs. Off at first |
| [Native plugins](https://deck.usrutils.org/customize/plugins/) and [HTML widgets](https://deck.usrutils.org/customize/html-widgets/) | Write your own |
| [Plugins for other apps](https://deck.usrutils.org/customize/other-plugins/) | What works and what does not |
| [usrdeckctl](https://deck.usrutils.org/reference/usrdeckctl/) | The command line |
| [Settings and files](https://deck.usrutils.org/reference/settings/) | What usrdeck writes, and where |
| [Versions](https://deck.usrutils.org/versions/) | Why it is called `1-rw` |

## Build it yourself

This is for Linux, [and this for Windows](https://deck.usrutils.org/guide/install/#build-it-from-source). You need the current stable [Rust](https://rustup.rs), the [system packages for GPUI](https://gpui.rs/get-started), and the development files of WebKitGTK for GTK 4, libudev and libxkbcommon.

```sh
git clone https://github.com/usrutils/usrdeck
cd usrdeck
tools/install-linux.sh
```

usrdeck is written in [Rust](https://www.rust-lang.org) with [GPUI](https://gpui.rs), the UI framework from the makers of the Zed editor. [Build and contribute](https://deck.usrutils.org/project/contributing/) shows how to try it without a deck.

Contributions need a sign-off (`git commit -s`) under the [Developer Certificate of Origin](DCO.md).

## Trademarks

usrdeck is an independent project. It is not made, approved or supported by the makers of the devices, apps and services it works with.

Their names are trademarks of their owners, and usrdeck contains none of their code, artwork or software. [More about names](https://deck.usrutils.org/project/license/#trademarks). Plugins come from their authors, under their own licenses.

## License

usrdeck is licensed under the [European Union Public Licence v1.2](LICENSE) (EUPL-1.2), also available [in German](LICENSE.de). The documentation is under [CC BY-NC 4.0](LICENSES/CC-BY-NC-4.0.txt), and the example plugins and widgets are under [CC0 1.0](LICENSES/CC0-1.0.txt).

The usrdeck name and the logo files are **not** covered by the EUPL: all rights reserved, see [LicenseRef-usrdeck-Brand](LICENSES/LicenseRef-usrdeck-Brand.txt). Forks must use their own name and logo. The icon packs and the fonts Hack and DejaVu Sans keep their own licenses, listed in [REUSE.toml](REUSE.toml).

usrdeck is part of [usrutils](https://github.com/usrutils).
