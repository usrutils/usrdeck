<!-- SPDX-FileCopyrightText: 2026 Arne K. -->
<!-- SPDX-License-Identifier: EUPL-1.2 -->

# Packages

[docs/releasing.md](../docs/releasing.md) says when to use what. `tools/fill-packages` puts the version and checksums into copies of the files for the AUR, winget and Scoop.

| Folder or file | For | State |
|---|---|---|
| `archive.sh` | The `.tar.gz` of a release, and everything for Windows | Made by the release workflow |
| `install.sh` | Installing that archive without root | Ready for the first release |
| `../tools/serve-installer` | Trying `install.sh` with a build of your own | |
| `nfpm.yaml`, `linux/packages.sh` | `.deb` and `.rpm` | Made by the release workflow |
| `aur/` | Arch: `usrdeck-bin`, `usrdeck`, `usrdeck-git` | Ready for the first release |
| `linux/usrdeckd.service` | The daemon in systemd, for each user | |
| `linux/70-usrdeck.rules` | The right to use the deck without root | |
| `../flake.nix` | Nix | Not tried yet. Run `nix flake lock` once and commit `flake.lock` |
| `windows/usrdeck.iss` | The installer, made with Inno Setup | Made and tried by the release workflow |
| `windows/try.ps1`, `windows/pictures.ps1` | Trying it on a build machine | |
| `install.ps1` | Installing the `.zip` on Windows | Tried by the release workflow |
| `winget/` | A pull request to `microsoft/winget-pkgs` | **Held back** |
| `scoop/` | A bucket `usrutils/scoop-bucket` | **Held back** |

**Held back** means: do not publish it before somebody has used usrdeck on Windows with a real deck. Then remove `continue-on-error` for Windows in both workflows as well.

`tools/install-linux.sh --package` knows where every file belongs. The archive, the packages and the AUR use it, so a new file has to be added only there, in `install.sh` and in `flake.nix`. On Windows there are only the programs and the licenses, see `archive.sh`.

`usrdeck-web.exe` contains the loader of WebView2 by Microsoft, so its license is in `third-party-licenses.txt`. That is only true when it is built with MSVC. A build with the GNU tools needs `WebView2Loader.dll` next to it.

## Licenses of others

Every package has `third-party-licenses.txt`, with the names and licenses of the libraries, icons and fonts in the programs. `tools/license-notices` writes it from what cargo has downloaded, without a network. It needs Python 3.11 or newer.

It fails when a library has a license that nobody has looked at, a text of the GPL or LGPL, or no text at all. Then look at the library in its repository, and write what you found into `tools/license-notices.toml`. The Check workflow runs it for all systems, so that does not first happen in a release.

## What it needs

| | |
|---|---|
| Building | Rust, and what `linux/build-packages.sh` lists for Ubuntu |
| `usrdeck` | libxcb, libxkbcommon, Vulkan or OpenGL |
| `usrdeckd` | libudev, libxkbcommon |
| `usrdeck-web` | WebKitGTK for GTK 4 (`webkitgtk-6.0`), and GTK 4.12 or newer. Optional: only HTML widgets and the settings pages of plugins use it. On Windows the WebView2 Runtime, which Windows 11 and most Windows 10 have. The installer does not download it |

## Versions

[docs/versions.md](../docs/versions.md) explains them. pacman, apt and dnf do not allow a hyphen, so 13.1-rwx is `13.1rwx` there and still sorts right. `usrdeck-git` has versions like `13.1rwx.r4.ga1b2c3d`: 4 commits after 13.1-rwx. winget and Scoop take 13.1-rwx as it is.
