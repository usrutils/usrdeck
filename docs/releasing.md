<!-- SPDX-FileCopyrightText: 2026 Arne K. -->
<!-- SPDX-License-Identifier: EUPL-1.2 -->

# Making a release

GitHub builds the files and puts them into a draft. Everything after that is done by hand. [versions.md](versions.md) explains the version numbers.

The examples use 13.1-rwx.

## Once, before the first release

- Make the repository public. The links in the packages and install scripts do not work while it is private.
- Make an account on [aur.archlinux.org](https://aur.archlinux.org) and add an SSH key to it. Check that the names `usrdeck`, `usrdeck-bin` and `usrdeck-git` are free.
- Start the Check workflow once by hand (Actions > Check > Run workflow).

## Every release

1. **Set the version.** Write `13.1.0-rwx` as `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, commit both and push. `tools/release-version` prints the result.
2. **Wait for the Check workflow** to pass on that commit. While the repository is private, a push does not start it: use Actions > Check > Run workflow.
3. **Tag it.** The tag is the version, without a v:

   ```sh
   git tag 13.1-rwx
   git push origin 13.1-rwx
   ```

   The message of that commit must not contain `[skip ci]`, because GitHub then skips the tag too. If it does, start it by hand: `gh workflow run release.yml --ref 13.1-rwx`.

4. **Wait for the Release workflow.** It stops when the tag does not fit `Cargo.toml`. It runs the checks again, builds for x86_64 and aarch64 and makes a draft. `r` and `rw` become pre-releases, `rwx` a normal release.
5. **Try a file from the draft**, write the release notes, and publish it. Now it is public.
6. **Fill in the packages:**

   ```sh
   tools/fill-packages 13.1-rwx
   ```

   It downloads `SHA256SUMS` from the release and writes finished files to `target/packages`.
7. **Update the AUR** (below).

To try the builds without a release, start the workflow by hand: Actions > Release > Run workflow. The files are then in its artifacts, and there is no draft.

If the workflow fails because of a mistake in the source, correct it. As long as nothing was published, you can delete the tag and the draft and use the same version again. After that, changed code needs a new number.

## AUR

Each package has its own Git repository. The first `git clone` of a free name gives an empty one, and the first push creates the package.

```sh
git clone ssh://aur@aur.archlinux.org/usrdeck-bin.git
cd usrdeck-bin
cp ../usrdeck/target/packages/aur/usrdeck-bin/{PKGBUILD,.SRCINFO} .
makepkg --syncdeps --cleanbuild    # does it build?
git add PKGBUILD .SRCINFO
git commit -m "Update to 13.1-rwx"
git push
```

Do the same for `usrdeck`. `usrdeck-git` takes its version from Git when somebody builds it, so it only needs a push when its `PKGBUILD` changes.

If only the `PKGBUILD` changes and not usrdeck, raise `pkgrel` and run `makepkg --printsrcinfo > .SRCINFO`.

## Try the install script

`tools/serve-installer` builds usrdeck, packs it like a release and serves it on `127.0.0.1`. It prints the command that installs from there, and one that removes it. With a finished build, give its folder: `tools/serve-installer target/release`.

The script takes the address from `USRDECK_INSTALL_FROM`. It only accepts `https://` addresses and `http://127.0.0.1` or `http://localhost`, and checks the checksum as always.

## Install commands

For the website. They work after the first release is published.

| Channel | Command |
|---|---|
| Script | `curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh \| sh` |
| Script, a certain version | the same with `\| sh -s -- --version 13.1-rwx` |
| Script, uninstall | the same with `\| sh -s -- --uninstall` |
| Arch, ready to use | `paru -S usrdeck-bin` |
| Arch, built from the release | `paru -S usrdeck` |
| Arch, newest source | `paru -S usrdeck-git` |
| Debian, Ubuntu | `sudo apt install ./usrdeck-13.1-rwx-linux-x86_64.deb` |
| Fedora | `sudo dnf install ./usrdeck-13.1-rwx-linux-x86_64.rpm` |
| Nix, try it | `nix run github:usrutils/usrdeck` |
| Nix, install it | `nix profile install github:usrutils/usrdeck` |

Without `--version`, the script takes the newest `rwx`. As long as there is none, it takes the newest `rw`, and then the newest `r`.

The .deb and .rpm do not come from a repository, so apt and dnf do not update them. Install the newer file to update.

No package starts `usrdeckd` by itself. Everybody does that once with `systemctl --user enable --now usrdeckd`.

The programs need glibc 2.39 or newer: Ubuntu 24.04, Debian 13, Fedora 40 or later. That comes from the Ubuntu that the release workflow builds on. It is the oldest one of GitHub with GTK 4.12, which `usrdeck-web` needs.
