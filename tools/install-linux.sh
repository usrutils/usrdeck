#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Installs usrdeck for the current user, or into PREFIX.
#
# Usage: [PREFIX=DIR] install-linux.sh [BUILD_DIR]
#        PREFIX=DIR install-linux.sh --package BUILD_DIR
#
# BUILD_DIR has the programs, for this processor. Without it, this builds them. --package is for packagers: PREFIX is
# then the /usr of the package, and nothing on this computer is changed besides.

set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
id=org.usrutils.usrdeck
package=no
if [[ ${1:-} == --package ]]; then
    package=yes
    shift
    : "${PREFIX:?--package needs PREFIX}" "${1:?--package needs BUILD_DIR}"
fi

if [[ $# -gt 0 ]]; then
    build=$1
else
    cargo build --release --locked --manifest-path "$root/Cargo.toml"
    build=${CARGO_TARGET_DIR:-$root/target}/release
fi

prefix=${PREFIX:-$HOME/.local}
mkdir -p -- "$prefix"
prefix=$(cd -- "$prefix" && pwd)
# systemd looks for the units of a user in ~/.local/share and for those of packages in /usr/lib.
units=$prefix/share/systemd/user
if [[ $package == yes ]]; then
    units=$prefix/lib/systemd/user
fi

# usrdeckd starts usrdeck-web from its own folder.
for program in usrdeck usrdeckd usrdeckctl usrdeck-web; do
    install -D -m 755 -- "$build/$program" "$prefix/bin/$program"
done
install -D -m 644 -- "$root/assets/linux/$id.desktop" "$prefix/share/applications/$id.desktop"
install -D -m 644 -- "$root/assets/logo/usrdeck-icon-dark.svg" \
    "$prefix/share/icons/hicolor/scalable/apps/$id.svg"
install -D -m 644 -- "$root/packaging/linux/usrdeckd.service" "$units/usrdeckd.service"
install -D -m 644 -- "$root/packaging/linux/70-usrdeck.rules" "$prefix/lib/udev/rules.d/70-usrdeck.rules"
if [[ $package == yes ]]; then
    install -d -- "$prefix/share/doc/usrdeck"
    "$root/tools/license-notices" "$prefix/share/doc/usrdeck/third-party-licenses.txt"
fi
complete() {
    mkdir -p -- "$(dirname -- "$2")"
    "$build/usrdeckctl" completions "$1" >"$2"
    chmod 644 -- "$2"
}
complete bash "$prefix/share/bash-completion/completions/usrdeckctl"
complete fish "$prefix/share/fish/vendor_completions.d/usrdeckctl.fish"
complete zsh "$prefix/share/zsh/site-functions/_usrdeckctl"
if [[ $package == yes ]]; then
    exit 0
fi

# The app menu and systemd do not look into ~/.local/bin everywhere, so they get the whole path.
if [[ $prefix == *[!A-Za-z0-9/._+-]* ]]; then
    echo "install-linux.sh: $prefix has characters that desktop entries do not allow." >&2
    exit 1
fi
sed -i "s|^Exec=usrdeck|Exec=$prefix/bin/usrdeck|" "$prefix/share/applications/$id.desktop"
sed -i "s|^ExecStart=[^ ]*usrdeckd|ExecStart=$prefix/bin/usrdeckd|" "$units/usrdeckd.service"
if command -v update-desktop-database >/dev/null; then
    update-desktop-database -q "$prefix/share/applications" || true
fi
if command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q -t -f "$prefix/share/icons/hicolor" || true
fi

echo "Installed usrdeck into $prefix"
if [[ :$PATH: != *":$prefix/bin:"* ]]; then
    echo "$prefix/bin is not in PATH, so the commands work only with their full path."
fi
if [[ ! -e /etc/udev/rules.d/70-usrdeck.rules && ! -e /usr/lib/udev/rules.d/70-usrdeck.rules ]]; then
    cat <<END

Your user may not open the deck yet. Allow it once, then connect the deck again:

  sudo install -m 644 $prefix/lib/udev/rules.d/70-usrdeck.rules /etc/udev/rules.d/
  sudo udevadm control --reload
END
fi
cat <<'END'

Start usrdeckd now and at every login:

  systemctl --user daemon-reload
  systemctl --user enable --now usrdeckd
END
