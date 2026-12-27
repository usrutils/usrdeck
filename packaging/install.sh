#!/bin/sh
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Installs usrdeck from a GitHub release for the current user, without root.
#
#   curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
#
# Run it again to update. Options: see --help.
#
# What it writes:
#   ~/.local/bin/usrdeck, usrdeckd, usrdeckctl and usrdeck-web
#   ~/.local/share/applications/org.usrutils.usrdeck.desktop
#   ~/.local/share/icons/hicolor/scalable/apps/org.usrutils.usrdeck.svg
#   ~/.local/share/systemd/user/usrdeckd.service
#   ~/.local/lib/udev/rules.d/70-usrdeck.rules, which only works after you copy it to /etc
#
# The checksum finds broken downloads. It comes from the same place as the program, so it does not
# help against somebody who can change the release.

set -eu

REPO=usrutils/usrdeck
ID=org.usrutils.usrdeck
RULE=70-usrdeck.rules
# The programs are built on Ubuntu 24.04.
GLIBC=2.39
# For tests with another server.
API=${USRDECK_INSTALL_API:-https://api.github.com/repos/$REPO/releases?per_page=100}
DOWNLOAD=${USRDECK_INSTALL_DOWNLOAD:-https://github.com/$REPO/releases/download}

# Colors and drawings only for somebody who looks at it: not in files, not with NO_COLOR, and not in
# terminals that cannot show them.
fancy=no
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
	case ${LC_ALL:-${LC_CTYPE:-${LANG:-}}} in
	*UTF-8* | *utf-8* | *UTF8* | *utf8*) fancy=yes ;;
	esac
fi
if [ $fancy = yes ]; then
	esc=$(printf '\033')
	reset="${esc}[0m" bold="${esc}[1m" dim="${esc}[2m" red="${esc}[31m"
	case ${COLORTERM:-} in
	truecolor | 24bit) green="${esc}[38;2;63;209;95m" ;;
	*) green="${esc}[32m" ;;
	esac
else
	esc='' reset='' bold='' dim='' red='' green=''
fi

say() { printf '%s\n' "$*"; }
# One finished step.
ok() {
	if [ $fancy = yes ]; then
		printf '\r%s[K  %s✓%s %s\n' "$esc" "$green" "$reset" "$1"
	else
		say "$1"
	fi
}
# A path as people write it.
short() {
	case $1 in
	"$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
	*) printf '%s' "$1" ;;
	esac
}
note() {
	if [ $fancy = yes ]; then
		printf '    %s%s%s\n' "$dim" "$1" "$reset"
	else
		say "$1"
	fi
}
die() {
	if [ $fancy = yes ]; then
		printf '\r%s[K  %s✗ %s%s\n' "$esc" "$red" "$1" "$reset" >&2
	else
		printf 'install.sh: %s\n' "$1" >&2
	fi
	shift
	for line in "$@"; do
		printf '    %s\n' "$line" >&2
	done
	exit 1
}
# The logo, one character for two of its pixels.
logo() {
	[ $fancy = yes ] || return 0
	w="$reset$bold" g="$reset$green"
	printf '\n'
	while IFS= read -r line; do
		printf '  %s%s\n' "$line" "$reset"
		sleep 0.04 2>/dev/null || true
	done <<EOF
 ${w}▄ ▄  ${g}█▀▀████▀▀█                 ${w}▄             ▄
${w}▄█▄█▄ ${g}█▄▄████▄▄█  ${w}▄▄▄▄ ▄ ▄▄   ▄▄ █  ▄▄▄   ▄▄▄  █  ▄
${w}▄█▄█▄ ${g}█  ████  █ ${w}▀▄▄▄  █▀  ▀ █  ▀█ █▄▄▄█ █   ▀ █▄▀
 ${w}█ █  ${g}█▀▀█▀▀█▀▀█ ${w}▄▄▄▄▀ █     ▀▄▄▄█ ▀▄▄▄  ▀▄▄▄▀ █ ▀▄
      ${g}█▄▄█▄▄█▄▄█
EOF
	printf '\n'
}
has() { command -v "$1" >/dev/null 2>&1; }

usage() {
	cat <<EOF
Installs usrdeck for the current user, without root.

Usage: install.sh [OPTION]

  --version VERSION  Install this version, for example 13.1-rwx
  --uninstall        Remove usrdeck. Your settings stay
  -h, --help         Show this help

Without --version it takes the newest finished version (rwx). If there is none yet, it takes the
newest late test (rw), and then the newest early test (r).
EOF
}

version=
uninstall=no
while [ $# -gt 0 ]; do
	case $1 in
	--version)
		[ $# -ge 2 ] || die "--version needs a version, for example 13.1-rwx"
		version=$2
		shift
		;;
	--version=*) version=${1#--version=} ;;
	--uninstall) uninstall=yes ;;
	-h | --help)
		usage
		exit 0
		;;
	*) die "unknown option $1" "Try --help." ;;
	esac
	shift
done
if [ -n "$version" ]; then
	# It becomes part of an address and of file names.
	printf '%s\n' "$version" | grep -Eqx '[1-9][0-9]*(\.[1-9][0-9]*)?-(r|rw|rwx)' ||
		die "$version is not a version of usrdeck" "They look like 13-rw or 13.1-rwx."
fi

case ${HOME:-} in
/*) ;;
*) die "HOME is not set, so there is no place to install to" ;;
esac
bin=$HOME/.local/bin
apps=$HOME/.local/share/applications
icons=$HOME/.local/share/icons/hicolor
units=$HOME/.local/share/systemd/user
rules=$HOME/.local/lib/udev/rules.d
[ "$(uname -s)" = Linux ] || die "usrdeck only runs on Linux"
# The app menu and systemd read these paths, and both have their own rules for special characters.
case $HOME in
*[!A-Za-z0-9/._+-]*) die "$HOME has characters that this script cannot write into the app menu" \
	"Install a package instead, or build usrdeck from source." ;;
esac

update_menus() {
	if has update-desktop-database; then
		update-desktop-database -q "$apps" 2>/dev/null || true
	fi
	if has gtk-update-icon-cache; then
		gtk-update-icon-cache -q -t -f "$icons" 2>/dev/null || true
	fi
}

has_systemd() { has systemctl && systemctl --user show-environment >/dev/null 2>&1; }

logo
if [ "$uninstall" = yes ]; then
	if [ -e "$units/usrdeckd.service" ] && has_systemd; then
		systemctl --user disable --now usrdeckd.service 2>/dev/null || true
	fi
	removed=no
	for path in "$bin/usrdeck" "$bin/usrdeckd" "$bin/usrdeckctl" "$bin/usrdeck-web" "$apps/$ID.desktop" \
		"$icons/scalable/apps/$ID.svg" "$units/usrdeckd.service" "$rules/$RULE"; do
		if [ -e "$path" ] || [ -L "$path" ]; then
			rm -f -- "$path"
			ok "Removed $(short "$path")"
			removed=yes
		fi
	done
	if [ "$removed" = no ]; then
		say "usrdeck is not installed in $HOME/.local"
		exit 0
	fi
	update_menus
	note "Your profiles and settings are still there, in $(short "${XDG_CONFIG_HOME:-$HOME/.config}/usrutils/usrdeck")."
	if [ -e "/etc/udev/rules.d/$RULE" ]; then
		note "To remove the last file: sudo rm /etc/udev/rules.d/$RULE"
	fi
	exit 0
fi

arch=$(uname -m)
case $arch in
x86_64 | amd64) arch=x86_64 ;;
aarch64 | arm64) arch=aarch64 ;;
*) die "there is no usrdeck for the processor $arch" "There are builds for x86_64 and aarch64." ;;
esac
libc=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
case $libc in
"glibc "*) libc=${libc#glibc } ;;
*) die "usrdeck needs a Linux with glibc" "Systems with musl, like Alpine, have to build it from source." ;;
esac
oldest=$(printf '%s\n%s\n' "$GLIBC" "$libc" | sort -t . -k 1,1n -k 2,2n | head -n 1)
[ "$oldest" = "$GLIBC" ] ||
	die "usrdeck needs glibc $GLIBC or newer, and this system has $libc" "You can build it from source."

# Only https, also after a redirect. Tests give their own address.
fetch() {
	case $1 in
	https://*) https=yes ;;
	*) https=no ;;
	esac
	if has curl; then
		if [ $https = yes ]; then
			curl -fsSL --proto '=https' --tlsv1.2 -o "$2" -- "$1"
		else
			curl -fsSL -o "$2" -- "$1"
		fi
	elif has wget; then
		wget -q -O "$2" -- "$1"
	else
		die "neither curl nor wget is installed"
	fi
}

megabytes() { printf '%s.%s' $(($1 / 1000000)) $(($1 % 1000000 / 100000)); }

# Like fetch, with a bar. $3 is the size in bytes, or nothing if it is not known.
fetch_with_bar() {
	if [ $fancy = no ]; then
		fetch "$1" "$2"
		return
	fi
	: >"$2"
	fetch "$1" "$2" &
	loading=$!
	printf '%s[?25l' "$esc"
	while kill -0 "$loading" 2>/dev/null; do
		bar "$(wc -c <"$2")" "$3"
		sleep 0.1 2>/dev/null || sleep 1
	done
	result=0
	wait "$loading" || result=$?
	loading=
	printf '\r%s[K%s[?25h' "$esc" "$esc"
	return $result
}
bar() {
	now=$(($1))
	if [ -z "$2" ]; then
		printf '\r%s[K  %s↓%s %s MB' "$esc" "$green" "$reset" "$(megabytes "$now")"
		return
	fi
	[ "$now" -le "$2" ] || now=$2
	full=$((now * 30 / $2)) done='' rest=''
	i=0
	while [ $i -lt 30 ]; do
		if [ $i -lt $full ]; then done="$done█"; else rest="$rest░"; fi
		i=$((i + 1))
	done
	printf '\r%s[K  %s%s%s%s%s %3s%%  %s%s of %s MB%s' "$esc" "$green" "$done" "$dim" "$rest" "$reset" \
		$((now * 100 / $2)) "$dim" "$(megabytes "$now")" "$(megabytes "$2")" "$reset"
}

checksum() {
	if has sha256sum; then
		sha256sum -- "$1"
	elif has shasum; then
		shasum -a 256 -- "$1"
	else
		die "neither sha256sum nor shasum is installed, so the download cannot be checked"
	fi | cut -d ' ' -f 1
}

tmp=$(mktemp -d)
loading=
finish() {
	if [ -n "$loading" ]; then
		kill "$loading" 2>/dev/null || true
	fi
	if [ $fancy = yes ]; then
		printf '%s[?25h' "$esc"
	fi
	rm -rf -- "$tmp"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [ -z "$version" ]; then
	fetch "$API" "$tmp/releases" ||
		die "cannot read the list of releases" "Check your network, or name a version with --version."
	# The newest one is first.
	tags=$(grep -Eo '"tag_name": *"[^"]*"' "$tmp/releases" | cut -d '"' -f 4 || true)
	for letters in rwx rw r; do
		version=$(printf '%s\n' "$tags" | grep -Ex "[1-9][0-9]*(\.[1-9][0-9]*)?-$letters" | head -n 1 || true)
		[ -z "$version" ] || break
	done
	[ -n "$version" ] || die "there is no release of usrdeck yet"
fi

name=usrdeck-$version-linux-$arch
# Only the list of releases says how large it is. Without it, the bar just counts.
size=
if [ -f "$tmp/releases" ]; then
	size=$(tr ',' '\n' <"$tmp/releases" | awk -v name="\"$name.tar.gz\"" '
		/"name":/ { found = index($0, name) > 0 }
		found && /"size":/ { gsub(/[^0-9]/, ""); print; exit }')
fi
if [ $fancy = yes ]; then
	printf '  %sInstalling usrdeck %s%s %sfor %s%s\n\n' "$bold" "$version" "$reset" "$dim" "$arch" "$reset"
else
	say "Downloading usrdeck $version for $arch"
fi
fetch_with_bar "$DOWNLOAD/$version/$name.tar.gz" "$tmp/usrdeck.tar.gz" "$size" ||
	die "cannot download $name.tar.gz" "Check your network, and if this version has a file for your processor:" \
		"https://github.com/$REPO/releases/tag/$version"
fetch "$DOWNLOAD/$version/SHA256SUMS" "$tmp/SHA256SUMS" || die "cannot download SHA256SUMS"
wanted=$(awk -v name="$name.tar.gz" '$2 == name || $2 == "*" name { print $1; exit }' "$tmp/SHA256SUMS")
[ -n "$wanted" ] || die "SHA256SUMS has no line for $name.tar.gz"
[ "$(checksum "$tmp/usrdeck.tar.gz")" = "$wanted" ] ||
	die "the checksum of $name.tar.gz is wrong, so nothing was installed" "Please try again."
if [ $fancy = yes ]; then
	ok "Downloaded $(megabytes "$(($(wc -c <"$tmp/usrdeck.tar.gz")))") MB, and the checksum is right"
fi

tar -xzf "$tmp/usrdeck.tar.gz" -C "$tmp"
new=$tmp/$name

# This finds missing libraries, before anything is replaced.
for program in usrdeck usrdeckd usrdeckctl; do
	"$new/bin/$program" --version >/dev/null ||
		die "$program does not start here, so nothing was installed" "The message above names what is missing."
done

mkdir -p -- "$bin" "$apps" "$icons/scalable/apps" "$units" "$rules"
for program in usrdeck usrdeckd usrdeckctl usrdeck-web; do
	# A running program keeps its old file.
	cp -- "$new/bin/$program" "$bin/$program.new"
	chmod 755 "$bin/$program.new"
	mv -f -- "$bin/$program.new" "$bin/$program"
done
cp -- "$new/share/icons/hicolor/scalable/apps/$ID.svg" "$icons/scalable/apps/$ID.svg"
cp -- "$new/lib/udev/rules.d/$RULE" "$rules/$RULE"
# Neither looks into ~/.local/bin on every system.
sed "s|^Exec=usrdeck|Exec=$bin/usrdeck|" "$new/share/applications/$ID.desktop" >"$apps/$ID.desktop"
sed "s|^ExecStart=[^ ]*usrdeckd|ExecStart=$bin/usrdeckd|" "$new/lib/systemd/user/usrdeckd.service" \
	>"$units/usrdeckd.service"
update_menus
ok "Installed usrdeck, usrdeckd, usrdeckctl and usrdeck-web in $(short "$bin")"

if has ldd && ldd "$bin/usrdeck-web" 2>/dev/null | grep -q 'not found'; then
	note "WebKitGTK is missing. HTML widgets and the settings of some plugins need it."
fi
if has_systemd; then
	systemctl --user daemon-reload || true
	if systemctl --user is-active --quiet usrdeckd.service; then
		systemctl --user restart usrdeckd.service && ok "Restarted usrdeckd"
	fi
fi

[ $fancy = no ] || printf '\n'
if [ ! -e "/etc/udev/rules.d/$RULE" ] && [ ! -e "/usr/lib/udev/rules.d/$RULE" ]; then
	say "  Allow your user to open the deck, once. Then connect the deck again:"
	say "    sudo install -m 644 $(short "$rules/$RULE") /etc/udev/rules.d/"
	say "    sudo udevadm control --reload"
fi
say "  Start usrdeckd now and at every login:"
say "    systemctl --user enable --now usrdeckd"
case :${PATH:-}: in
*:"$bin":*) say "  Then open usrdeck from your apps, or type usrdeck." ;;
*)
	say "  Then open usrdeck from your apps, or type $(short "$bin")/usrdeck."
	note "$(short "$bin") is not in PATH, so in a terminal the commands need their full path."
	;;
esac
