#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Packs the built programs with their licenses for a release.
#
# Usage: archive.sh BUILD_DIR SYSTEM ARCH OUT_DIR
#   BUILD_DIR has the programs, such as target/release. SYSTEM is linux or windows, ARCH is x86_64
#   or aarch64.
#
# Makes usrdeck-VERSION-linux-ARCH.tar.gz, or on Windows, in Git Bash and with Inno Setup:
#   usrdeck-VERSION-windows-ARCH.zip           for install.ps1 and package managers
#   usrdeck-VERSION-windows-ARCH-setup.exe
#   usrdeck-VERSION-windows-ARCH-portable.zip  keeps its files in the folder usrdeck-data

set -euo pipefail

if [[ $# -ne 4 ]]; then
    echo "Usage: archive.sh BUILD_DIR SYSTEM ARCH OUT_DIR" >&2
    exit 2
fi
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
build=$(cd -- "$1" && pwd)
system=$2 arch=$3
mkdir -p -- "$4"
out=$(cd -- "$4" && pwd)
version=$("$root/tools/release-version")
name=usrdeck-$version-$system-$arch

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
dir=$work/$name
mkdir "$dir"
cp -R "$root/LICENSE" "$root/LICENSE.de" "$root/LICENSES" "$root/README.md" "$root/REUSE.toml" "$dir/"

case $system in
linux)
    # install-linux.sh knows where everything belongs, so the archive is a finished prefix.
    PREFIX=$dir "$root/tools/install-linux.sh" --package "$build"
    # The same files give the same archive.
    time=${SOURCE_DATE_EPOCH:-$(date +%s)}
    tar -C "$work" --sort=name --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX \
        --mtime="@$time" -cf - "$name" | gzip -n -9 >"$out/$name.tar.gz"
    ;;
windows)
    # usrdeckd looks for usrdeck-web in its own folder.
    cp "$build/usrdeck.exe" "$build/usrdeckd.exe" "$build/usrdeckctl.exe" "$build/usrdeck-web.exe" "$dir/"
    python "$root/tools/license-notices" "$dir/third-party-licenses.txt"
    (cd "$work" && 7z a -tzip -bd "$name.zip" "$name" >/dev/null)
    mv "$work/$name.zip" "$out/"
    number=$("$root/tools/release-version" --number)
    if [[ $number != *.* ]]; then
        number+=.0
    fi
    # Without this, Git Bash takes /DVersion for a path.
    MSYS_NO_PATHCONV=1 "${ISCC:-/c/Program Files (x86)/Inno Setup 6/ISCC.exe}" /Qp \
        "/DVersion=$version" "/DNumber=$number.0.0" \
        "/DSource=$(cygpath -w "$dir")" "/DOut=$(cygpath -w "$out")" \
        "$(cygpath -w "$root/packaging/windows/usrdeck.iss")"
    # The same with a folder for its files. The text also keeps the folder: some programs skip
    # empty ones when they unpack.
    mv "$dir" "$dir-portable"
    mkdir "$dir-portable/usrdeck-data"
    cat >"$dir-portable/usrdeck-data/About this folder.txt" <<'END'
usrdeck keeps its profiles, settings and everything else in this folder, because it is next to the
programs. Take all of it to another computer to have the same usrdeck there.

Without this folder, usrdeck uses the usual places of Windows.
END
    (cd "$work" && 7z a -tzip -bd "$name-portable.zip" "$name-portable" >/dev/null)
    mv "$work/$name-portable.zip" "$out/"
    ;;
*)
    echo "archive.sh: unknown system $system" >&2
    exit 2
    ;;
esac
