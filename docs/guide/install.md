<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Install usrdeck

usrdeck runs on Linux with Wayland or X11. All files are on the [releases page](https://github.com/usrutils/usrdeck/releases) on GitHub.

## With the script

This downloads usrdeck, compares its checksum and installs it for your user, without root rights:

```sh
curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
```

Run it again to update. To remove usrdeck, add `-s -- --uninstall` after `sh`. Your profiles stay.

The script cannot give you the right to use the deck, because that needs root. It prints two commands for it. Run them once, plug the deck in again, and log out and in.

## With a package

| System | |
|---|---|
| Debian, Ubuntu | Download the `.deb` and run `sudo apt install ./FILE.deb` |
| Fedora | Download the `.rpm` and run `sudo dnf install ./FILE.rpm` |
| Arch | `usrdeck-bin`, `usrdeck` or `usrdeck-git` from the AUR |

The packages bring the udev rule along. After the first installation, plug the deck in again, and log out and in. Install the newer file to update a `.deb` or `.rpm`.

The programs need glibc 2.39 or newer: Ubuntu 24.04, Debian 13, Fedora 40 or later. There are builds for x86_64 and aarch64.

## What gets installed

| Program | |
|---|---|
| `usrdeck` | The window in which you set up the deck |
| `usrdeckd` | The daemon. It runs the deck in the background, also when the window is closed |
| `usrdeckctl` | [Controls the daemon](../reference/usrdeckctl.md) from a terminal or a script |
| `usrdeck-web` | Shows [HTML widgets](../customize/html-widgets.md) and settings pages of plugins |

!!! note "What the udev rule allows"
    It lets the user at the screen use Elgato devices and create virtual keyboards. usrdeck needs the second part for shortcuts, text and media keys. It also means that any program of that user can type keys. If you do not want that, remove the line with `uinput` from `70-usrdeck.rules`, and only these three actions stop working.

## Start it

Open **usrdeck** from your app menu. The window starts the daemon if it is not running yet.

To have the deck ready after every login, turn on **Settings > Deck > Start with the session**. In a terminal, this does the same:

```sh
systemctl --user enable --now usrdeckd
```

Only one program can use a deck at a time. Quit OpenDeck or other deck software first, and take it out of your autostart. usrdeck shows which program has the deck and takes over as soon as that one ends.

## Extra programs

These are optional:

| Program | For |
|---|---|
| WebKitGTK for GTK 4 (`webkitgtk-6.0`) | HTML widgets, and settings pages of Elgato-format plugins |
| Node.js | Elgato-format plugins written in JavaScript |
| Wine | Elgato-format plugins that only have a program for Windows |

## Build it from source

You need the current stable [Rust](https://rustup.rs), the [system packages for GPUI](https://gpui.rs/get-started), and the development files of WebKitGTK for GTK 4, libudev and libxkbcommon. On Ubuntu, `packaging/linux/build-packages.sh` installs all of them.

```sh
git clone https://github.com/usrutils/usrdeck
cd usrdeck
tools/install-linux.sh
```

This builds usrdeck and installs it into `~/.local`. At the end it prints what is left to do.
