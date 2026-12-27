<!-- SPDX-FileCopyrightText: 2026 Arne K. -->
<!-- SPDX-License-Identifier: EUPL-1.2 -->

# Packages

[docs/releasing.md](../docs/releasing.md) says when to use what. `tools/fill-packages` puts the version and checksums into copies of the files for the AUR.

| Folder or file | For | State |
|---|---|---|
| `archive.sh` | The `.tar.gz` of a release | Made by the release workflow |
| `install.sh` | Installing that archive without root | Ready for the first release |
| `../tools/serve-installer` | Trying `install.sh` with a build of your own | |
| `nfpm.yaml`, `linux/packages.sh` | `.deb` and `.rpm` | Made by the release workflow |
| `aur/` | Arch: `usrdeck-bin`, `usrdeck`, `usrdeck-git` | Ready for the first release |
| `linux/usrdeckd.service` | The daemon in systemd, for each user | |
| `linux/70-usrdeck.rules` | The right to use the deck without root | |
| `../flake.nix` | Nix | Not tried yet. Run `nix flake lock` once and commit `flake.lock` |

`tools/install-linux.sh --package` knows where every file belongs. The archive, the packages and the AUR use it, so a new file has to be added only there, in `install.sh` and in `flake.nix`.

## What it needs

| | |
|---|---|
| Building | Rust, and what `linux/build-packages.sh` lists for Ubuntu |
| `usrdeck` | libxcb, libxkbcommon, Vulkan or OpenGL |
| `usrdeckd` | libudev, libxkbcommon |
| `usrdeck-web` | WebKitGTK for GTK 4 (`webkitgtk-6.0`), and GTK 4.12 or newer. Optional: only HTML widgets and the settings pages of plugins use it |

## Versions

[docs/versions.md](../docs/versions.md) explains them. pacman, apt and dnf do not allow a hyphen, so 13.1-rwx is `13.1rwx` there and still sorts right. `usrdeck-git` has versions like `13.1rwx.r4.ga1b2c3d`: 4 commits after 13.1-rwx.
