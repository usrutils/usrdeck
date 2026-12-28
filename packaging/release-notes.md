<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

This is the first version of usrdeck, an editor and daemon for stream controllers. A window sets up the keys, dials and the touch strip, and a small daemon runs the deck in the background.

It comes with clocks and timers, shortcuts, commands, volume, music, a system monitor, weather, slideshows and folders, and 17 families of icons. `usrdeckctl` controls all of it from a terminal. Plugins can add more.

## What is not tested

- Only a Stream Deck + was used as a real deck. [Other models](https://deck.usrutils.org/guide/decks/) should work, but nobody has tried them.
- The version for Windows is new and has not been used with a real deck. HTML widgets, OpenXLR and some other parts [are missing there](https://deck.usrutils.org/guide/linux-and-windows/).
- The builds for aarch64 have only run on a build machine.

`rw` means: good for daily use, if you keep a copy of your profiles. Please [write an issue](https://github.com/usrutils/usrdeck/issues) if something is wrong.

## Download

| System | |
|---|---|
| **Windows** 10 and 11 | [Installer](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-windows-x86_64-setup.exe) or [portable .zip](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-windows-x86_64-portable.zip) |
| **Debian, Ubuntu**, x86_64 | [.deb](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-x86_64.deb) |
| **Debian, Ubuntu**, aarch64 | [.deb](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-aarch64.deb) |
| **Fedora**, x86_64 | [.rpm](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-x86_64.rpm) |
| **Fedora**, aarch64 | [.rpm](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-aarch64.rpm) |

On every other Linux, and also on these, this installs usrdeck for your user:

```sh
curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
```

usrdeck needs glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40), or Windows 10 version 1809 or newer. The files for Windows are not signed, so Windows warns you before the first start. [This is how to open them, and what to do after installing](https://deck.usrutils.org/guide/install/).

`SHA256SUMS` has the checksum of every file. [What the letters in the version mean](https://github.com/usrutils/usrdeck/blob/main/docs/versions.md).

usrdeck is an independent project. It is not made, approved or supported by the makers of the devices it works with.
