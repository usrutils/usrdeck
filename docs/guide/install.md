<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Install usrdeck

usrdeck runs on Linux with Wayland or X11, and on Windows 10 and 11. All files are on the [releases page](https://github.com/usrutils/usrdeck/releases) on GitHub.

The version for Windows is new. It is tested with a Stream Deck + XL and a Stream Deck XL. [Linux and Windows](linux-and-windows.md) says what is different and what is missing there.

Only one program can use a deck at a time. Quit other deck software first, and take it out of your autostart. usrdeck shows when another program has the deck, and takes over as soon as that one ends.

## Linux

### With the script

This downloads usrdeck, compares its checksum and installs it for your user, without root rights:

```sh
curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
```

Run it again to update. A daemon that systemd started is restarted then.

Before an update, the script saves a copy of your profiles and settings in `~/.local/share/usrutils/usrdeck/backups` and keeps the 10 newest. If that does not work, it installs nothing. To go back to a copy, quit usrdeck, move `~/.config/usrutils/usrdeck` out of the way and unpack the file:

```sh
tar -xzf ~/.local/share/usrutils/usrdeck/backups/settings-DATE.tar.gz -C ~/.config
```

One step needs root: the udev rule that lets you use the deck. The script shows the commands, says what the rule allows and asks before it runs them with `sudo`. If you say no, or if there is no terminal to ask in, it changes nothing as root, and you can run the commands later. If usrdeck does not find the deck afterwards, plug it in again, or log out and in.

At the end, the script also says if `~/.local/bin` is not in your PATH, and if another program has the deck right now. It does not stop that program.

These options go after `sh -s --`:

| Option | |
|---|---|
| `--version 13.1-rwx` | Installs this version |
| `--uninstall` | Removes usrdeck and asks whether to remove the udev rule too. Your profiles and the [plugin folder](../customize/plugins.md) stay |
| `--help` | Shows the options |

### With a package

| System | |
|---|---|
| Debian, Ubuntu | Download the `.deb` and run `sudo apt install ./FILE.deb` |
| Fedora | Download the `.rpm` and run `sudo dnf install ./FILE.rpm` |

The packages bring the udev rule along. After the first installation, plug the deck in again, and log out and in. Install the newer file to update a `.deb` or `.rpm`.

The programs need glibc 2.39 or newer: Ubuntu 24.04, Debian 13, Fedora 40 or later. There are builds for x86_64 and aarch64.

### What gets installed { #what-gets-installed }

| Program | |
|---|---|
| `usrdeck` | The window in which you set up the deck |
| `usrdeckd` | The daemon. It runs the deck in the background, also when the window is closed |
| `usrdeckctl` | [Controls the daemon](../reference/usrdeckctl.md) from a terminal or a script |
| `usrdeck-web` | Shows [HTML widgets](../customize/html-widgets.md) and settings pages of plugins. On Windows it needs the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) of Microsoft, which Windows 11 and most Windows 10 have |

!!! note "What the udev rule allows"
    It lets the user at the screen use stream controllers and create virtual keyboards. usrdeck needs the second part for shortcuts, text and media keys. It also means that any program of that user can type keys. If you do not want that, remove the line with `uinput` from `70-usrdeck.rules`, and only these three actions stop working.

The script puts everything into `~/.local`: the programs into `~/.local/bin`, and the menu entry, the icon, the systemd unit and the completions of `usrdeckctl` for bash, fish and zsh into `~/.local/share`. zsh does not look there by itself, so the script shows the line for your `~/.zshrc`.

### Start it

Open **usrdeck** from your app menu. The window starts the daemon if it is not running yet.

To have the deck ready after every login, turn on **Settings > Deck > Start with the session**. In a terminal, this does the same:

```sh
systemctl --user enable --now usrdeckd
```

### Extra programs

These are optional:

| Program | For |
|---|---|
| WebKitGTK for GTK 4 (`webkitgtk-6.0`) | HTML widgets, and settings pages of [plugins made for other apps](../customize/other-plugins.md) |
| Node.js | Plugins made for other apps that are written in JavaScript |
| Wine | Plugins made for other apps that only have a program for Windows |

## Windows

usrdeck needs Windows 10 version 1809 or newer, or Windows 11, on a 64-bit processor from Intel or AMD. It needs no driver for the deck and no administrator rights.

### With the installer { #windows-installer }

Download `usrdeck-…-windows-x86_64-setup.exe` and open it. It installs usrdeck for your user and adds it to the start menu. You can choose whether usrdeck starts when you log in, and whether `usrdeckctl` works in a terminal.

!!! warning "Windows does not know who made it"
    The files are not signed, because a certificate costs money every year. So your browser may ask whether you want to keep the file, and Windows may say that it protected your PC. Choose **More info** and then **Run anyway**.

    If Smart App Control is on in Windows 11, it can block usrdeck, and it has no button to allow a single program.

To check the download, compare this with the line in `SHA256SUMS` on the releases page:

```powershell
Get-FileHash .\usrdeck-13.1-rwx-windows-x86_64-setup.exe
```

To update, open the installer of the newer version. It closes the window and the daemon, copies your profiles and settings to `%LOCALAPPDATA%\usrutils\usrdeck\data\backups`, where the 10 newest copies stay, and starts the daemon again. To go back to a copy, quit usrdeck and replace the folder `%APPDATA%\usrutils\usrdeck` with it.

### With PowerShell { #windows-script }

This downloads usrdeck, compares its checksum and installs it to the same folder:

```powershell
irm https://github.com/usrutils/usrdeck/raw/main/packaging/install.ps1 | iex
```

Run it again to update. It makes a copy of your profiles and settings too. For a certain version, or to remove usrdeck:

```powershell
& ([scriptblock]::Create((irm https://github.com/usrutils/usrdeck/raw/main/packaging/install.ps1))) -Version 13.1-rwx
& ([scriptblock]::Create((irm https://github.com/usrutils/usrdeck/raw/main/packaging/install.ps1))) -Uninstall
```

### Portable

`usrdeck-…-windows-x86_64-portable.zip` needs no installation. Unpack it and start `usrdeck.exe`. Everything that usrdeck saves goes into the folder `usrdeck-data` next to it, so you can take both to another computer.

### Start it { #windows-start }

Open **usrdeck** from the start menu. The window starts the daemon `usrdeckd` if it is not running yet. The daemon has an icon next to the clock and goes on when you close the window.

The deck is ready after every login, unless you turned that off in the setup. The switch is **Settings > Deck > Start with Windows**.

## Remove it

- **Script on Linux:** `curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh -s -- --uninstall`
- **.deb and .rpm:** `sudo apt remove usrdeck` or `sudo dnf remove usrdeck`
- **Windows:** in the Windows settings under **Apps**. It asks whether to delete your profiles and settings too

Everywhere else, your profiles and settings stay. [Settings and files](../reference/settings.md) lists the folders.

## Build it from source { #build-it-from-source }

On Linux you need the current stable [Rust](https://rustup.rs), the [system packages for GPUI](https://gpui.rs/get-started), and the development files of WebKitGTK for GTK 4, libudev and libxkbcommon. On Ubuntu, `packaging/linux/build-packages.sh` installs all of them.

```sh
git clone https://github.com/usrutils/usrdeck
cd usrdeck
tools/install-linux.sh
```

This builds usrdeck and installs it into `~/.local`. At the end it prints what is left to do.

On Windows you need Rust and the C++ build tools of Visual Studio, which the installer of Rust offers to install:

```powershell
cargo build --release --workspace
```

The programs are then in `target\release`.
