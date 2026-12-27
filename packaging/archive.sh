#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Packs the built programs with their licenses for a release.
#
# Usage: archive.sh BUILD_DIR ARCH OUT_DIR
#   BUILD_DIR has the programs, such as target/release. ARCH is x86_64 or aarch64.
#
# Makes usrdeck-VERSION-linux-ARCH.tar.gz.

set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "Usage: archive.sh BUILD_DIR ARCH OUT_DIR" >&2
    exit 2
fi
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
build=$(cd -- "$1" && pwd)
arch=$2
mkdir -p -- "$3"
out=$(cd -- "$3" && pwd)
version=$("$root/tools/release-version")
name=usrdeck-$version-linux-$arch

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# install-linux.sh knows where everything belongs, so the archive is a finished prefix.
PREFIX="$work/$name" "$root/tools/install-linux.sh" --package "$build"
cp -R "$root/LICENSE" "$root/LICENSE.de" "$root/LICENSES" "$root/README.md" "$root/REUSE.toml" "$work/$name/"

# The same files give the same archive.
time=${SOURCE_DATE_EPOCH:-$(date +%s)}
tar -C "$work" --sort=name --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX \
    --mtime="@$time" -cf - "$name" | gzip -n -9 >"$out/$name.tar.gz"
