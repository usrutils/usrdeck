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
#   ~/.local/share/bash-completion/completions/usrdeckctl
#   ~/.local/share/fish/vendor_completions.d/usrdeckctl.fish
#   ~/.local/share/zsh/site-functions/_usrdeckctl
#   ~/.local/share/doc/usrdeck/third-party-licenses.txt
#   ~/.local/lib/udev/rules.d/70-usrdeck.rules
#   ~/.local/share/usrutils/usrdeck/backups, a copy of your settings before an update
# And only if you say yes, with sudo:
#   /etc/udev/rules.d/70-usrdeck.rules
#
# The checksum finds broken downloads. It comes from the same place as the program, so it does not
# help against somebody who can change the release.

set -eu

REPO=usrutils/usrdeck
ID=org.usrutils.usrdeck
RULE=70-usrdeck.rules
# The programs are built on Ubuntu 24.04.
GLIBC=2.39
API="https://api.github.com/repos/$REPO/releases?per_page=100"
DOWNLOAD=https://github.com/$REPO/releases/download
# Another server, to try a build before it is a release. See tools/serve-installer.
FROM=${USRDECK_INSTALL_FROM:-}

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

It asks before it uses sudo, which is only for the udev rule that lets you use the deck.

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

if [ -n "$FROM" ]; then
	# Without https only from this computer. The first pattern also finds line breaks, which grep
	# would take as two addresses.
	case $FROM in
	*[!A-Za-z0-9.:/_-]*) allowed=no ;;
	*)
		allowed=no
		if printf '%s\n' "$FROM" | grep -Eqx \
			'http://(127\.0\.0\.1|localhost)(:[0-9]{1,5})?|https://[A-Za-z0-9.-]+(:[0-9]{1,5})?(/[A-Za-z0-9._/-]*)?'; then
			allowed=yes
		fi
		;;
	esac
	[ $allowed = yes ] || die "USRDECK_INSTALL_FROM is not an address that this script uses" \
		"It has to start with https://, or with http://127.0.0.1 for a server on this computer."
	API=${FROM%/}/releases
	DOWNLOAD=${FROM%/}
fi

case ${HOME:-} in
/*) ;;
*) die "HOME is not set, so there is no place to install to" ;;
esac
bin=$HOME/.local/bin
apps=$HOME/.local/share/applications
icons=$HOME/.local/share/icons/hicolor
doc=$HOME/.local/share/doc/usrdeck
units=$HOME/.local/share/systemd/user
rules=$HOME/.local/lib/udev/rules.d
bash_completions=$HOME/.local/share/bash-completion/completions
fish_completions=$HOME/.local/share/fish/vendor_completions.d
zsh_completions=$HOME/.local/share/zsh/site-functions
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

# Standard input is often this script itself, so the answer comes from the terminal. No is the
# answer when nobody is there.
ask() {
	# In its own shell, because a failure ends some shells here.
	[ -t 1 ] && (: </dev/tty) 2>/dev/null || return 1
	printf '  %s%s%s %s[y/N]%s ' "$bold" "$1" "$reset" "$dim" "$reset"
	answer=
	read -r answer </dev/tty || printf '\n'
	case $answer in
	[Yy] | [Yy][Ee][Ss]) return 0 ;;
	*) return 1 ;;
	esac
}
# sudo could read the rest of this script from standard input, so it gets the terminal there.
# shellcheck disable=SC2024
as_root() { sudo -- "$@" </dev/tty; }
command_line() { printf '    %s%s%s\n' "$green" "$1" "$reset"; }

# Whether the usrdeckd of this folder runs, also after its file was replaced.
is_running() {
	has pgrep || return 1
	for pid in $(pgrep -x usrdeckd || true); do
		case $(readlink "/proc/$pid/exe" 2>/dev/null || true) in
		"$bin/usrdeckd" | "$bin/usrdeckd (deleted)") return 0 ;;
		esac
	done
	return 1
}

# The names of other programs that have a deck open. It looks at their open files and leaves the
# deck alone.
deck_users() {
	for device in /sys/class/hidraw/hidraw*; do
		grep -qi '^HID_ID=[0-9A-F]*:00000FD9:' "$device/device/uevent" 2>/dev/null || continue
		for file in $(find /proc/[0-9]*/fd -lname "/dev/${device##*/}" 2>/dev/null || true); do
			process=${file%/fd/*}
			case $(readlink "$process/exe" 2>/dev/null || true) in
			"$bin/usrdeckd" | "$bin/usrdeckd (deleted)") continue ;;
			esac
			cat "$process/comm" 2>/dev/null || true
		done
	done | sort -u | tr '\n' ' ' | sed 's/ $//; s/ /, /g'
}

has_systemd() { has systemctl && systemctl --user show-environment >/dev/null 2>&1; }

logo
if [ "$uninstall" = yes ]; then
	if [ -e "$units/usrdeckd.service" ] && has_systemd; then
		systemctl --user disable --now usrdeckd.service 2>/dev/null || true
	fi
	# The window starts it without systemd.
	if is_running && [ -x "$bin/usrdeckctl" ]; then
		"$bin/usrdeckctl" quit >/dev/null 2>&1 || true
	fi
	removed=no
	for path in "$bin/usrdeck" "$bin/usrdeckd" "$bin/usrdeckctl" "$bin/usrdeck-web" "$apps/$ID.desktop" \
		"$icons/scalable/apps/$ID.svg" "$units/usrdeckd.service" "$rules/$RULE" \
		"$bash_completions/usrdeckctl" "$fish_completions/usrdeckctl.fish" "$zsh_completions/_usrdeckctl" \
		"$doc/third-party-licenses.txt"; do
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
	# usrdeck writes this itself for "Start with the session" without systemd.
	login=${XDG_CONFIG_HOME:-$HOME/.config}/autostart/org.usrutils.usrdeckd.desktop
	if grep -Fqxs "Exec=\"$bin/usrdeckd\"" "$login"; then
		rm -f -- "$login"
		ok "Removed $(short "$login")"
	fi
	if has_systemd; then
		systemctl --user daemon-reload || true
	fi
	update_menus
	note "Your profiles and settings are still there, in $(short "${XDG_CONFIG_HOME:-$HOME/.config}/usrutils/usrdeck")."
	if [ -e "/etc/udev/rules.d/$RULE" ]; then
		[ $fancy = no ] || printf '\n'
		say "  The udev rule is still there. This removes it for all users:"
		command_line "sudo rm /etc/udev/rules.d/$RULE"
		if has sudo && ask "Run it now?"; then
			if as_root rm -- "/etc/udev/rules.d/$RULE"; then
				ok "Removed /etc/udev/rules.d/$RULE"
			else
				note "That did not work, so the rule is still there."
			fi
		fi
	fi
	[ $fancy = no ] || printf '\n'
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

# Only https, also after a redirect in curl. The other case is a server on this computer.
fetch() {
	case $1 in
	https://*) https=yes ;;
	*) https=no ;;
	esac
	if has curl; then
		if [ $https = yes ]; then
			curl -fsSL --proto '=https' --tlsv1.2 -o "$2" -- "$1"
		else
			curl -fsS --proto '=http' --noproxy '*' -o "$2" -- "$1"
		fi
	elif has wget && [ $https = no ]; then
		wget -q --no-proxy --max-redirect=0 -O "$2" -- "$1"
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
if [ -n "$FROM" ]; then
	note "From $FROM, not from GitHub"
fi
fetch_with_bar "$DOWNLOAD/$version/$name.tar.gz" "$tmp/usrdeck.tar.gz" "$size" ||
	die "cannot download $name.tar.gz" "Check your network, and if this version has a file for your processor:" \
		"${FROM:-https://github.com/$REPO/releases/tag/$version}"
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

# A newer version may write files that this one cannot read, so keep them as they are now.
settings=${XDG_CONFIG_HOME:-$HOME/.config}
backups=${XDG_DATA_HOME:-$HOME/.local/share}/usrutils/usrdeck/backups
if [ -d "$settings/usrutils/usrdeck" ]; then
	backup=$backups/settings-$(date +%Y-%m-%d-%H%M%S).tar.gz
	# -h, because the folder can be a link into a collection of dotfiles.
	if ! { (umask 077 && mkdir -p -- "$backups" &&
		tar -chzf "$backup.new" -C "$settings" usrutils/usrdeck) &&
		tar -tzf "$backup.new" >/dev/null && mv -- "$backup.new" "$backup"; }; then
		rm -f -- "$backup.new"
		die "your settings cannot be copied to $(short "$backups"), so nothing was installed"
	fi
	ok "Saved a copy of your profiles and settings: $(short "$backup")"
	# The names sort by date. Only the 10 newest stay.
	set -- "$backups"/settings-[0-9]*.tar.gz
	while [ $# -gt 10 ]; do
		rm -f -- "$1"
		shift
	done
fi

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
mkdir -p -- "$doc"
cp -- "$new/share/doc/usrdeck/third-party-licenses.txt" "$doc/third-party-licenses.txt"
ok "Installed usrdeck, usrdeckd, usrdeckctl and usrdeck-web in $(short "$bin")"
ok "Added usrdeck to your app menu"

mkdir -p -- "$bash_completions" "$fish_completions" "$zsh_completions"
cp -- "$new/share/bash-completion/completions/usrdeckctl" "$bash_completions/usrdeckctl"
cp -- "$new/share/fish/vendor_completions.d/usrdeckctl.fish" "$fish_completions/usrdeckctl.fish"
cp -- "$new/share/zsh/site-functions/_usrdeckctl" "$zsh_completions/_usrdeckctl"
ok "Added completions for usrdeckctl to bash, fish and zsh"

restarted=no
if has_systemd; then
	systemctl --user daemon-reload || true
	if systemctl --user is-active --quiet usrdeckd.service; then
		if systemctl --user restart usrdeckd.service; then
			restarted=yes
			ok "Restarted usrdeckd"
		fi
	fi
fi
if [ $restarted = no ] && is_running; then
	note "usrdeckd still runs the old version. Stop it with usrdeckctl quit, then open usrdeck."
fi
if has ldd && ldd "$bin/usrdeck-web" 2>/dev/null | grep -q 'not found'; then
	note "WebKitGTK is missing. HTML widgets and the settings of some plugins need it."
fi

# A package brings its own rule.
if [ ! -e "/usr/lib/udev/rules.d/$RULE" ] && ! cmp -s "$rules/$RULE" "/etc/udev/rules.d/$RULE"; then
	printf '\n'
	if [ -e "/etc/udev/rules.d/$RULE" ]; then
		say "  The udev rule has changed since you installed it. It lets you use the deck and create"
	else
		say "  One step needs root, once. A udev rule lets you use the deck and create"
	fi
	say "  virtual keyboards, for shortcuts, text and media keys. With it, every program that you"
	say "  run can type keys. These are the commands:"
	printf '\n'
	command_line "sudo install -m 644 $(short "$rules/$RULE") /etc/udev/rules.d/"
	command_line "sudo udevadm control --reload"
	command_line "sudo udevadm trigger --sysname-match='hidraw*' --sysname-match=uinput"
	printf '\n'
	if has sudo && ask "Run them now?"; then
		if as_root install -m 644 -- "$rules/$RULE" "/etc/udev/rules.d/$RULE" &&
			as_root udevadm control --reload &&
			as_root udevadm trigger --sysname-match='hidraw*' --sysname-match=uinput; then
			ok "Installed the udev rule"
		else
			note "That did not work. usrdeck is installed, but it may not open the deck yet."
		fi
	else
		note "Nothing was changed as root. Run the commands yourself when you want to use the deck."
	fi
	note "If usrdeck does not find the deck afterwards, plug it in again, or log out and in."
fi

users=$(deck_users)
if [ -n "$users" ]; then
	printf '\n'
	say "  Your deck is in use by $users."
	note "Only one program can have it. usrdeck takes over when you quit the other one."
fi

[ $fancy = no ] || printf '\n'
case :${PATH:-}: in
*:"$bin":*)
	in_path=yes
	say "  Open it from your apps, or type $bold${green}usrdeck$reset"
	;;
*)
	in_path=no
	say "  Open it from your apps, or type $bold$green$(short "$bin")/usrdeck$reset"
	;;
esac
if ! has_systemd || ! systemctl --user is-enabled --quiet usrdeckd.service 2>/dev/null; then
	say "  To have the deck ready after every login:"
	command_line "systemctl --user enable --now usrdeckd"
fi
if [ $in_path = no ]; then
	say "  $(short "$bin") is not in PATH, so usrdeck and usrdeckctl need their full path. To add it:"
	# The variables are for the shell of the user.
	# shellcheck disable=SC2016
	case ${SHELL:-} in
	*/fish) command_line 'fish_add_path ~/.local/bin' ;;
	*/zsh) command_line "echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc" ;;
	*) command_line "echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc" ;;
	esac
	note "Then open a new terminal."
fi
case ${SHELL:-} in
*/zsh)
	if ! grep -Fqs '.local/share/zsh/site-functions' "${ZDOTDIR:-$HOME}/.zshrc"; then
		say "  zsh finds the completions with this line in ~/.zshrc, above compinit:"
		command_line 'fpath+=(~/.local/share/zsh/site-functions)'
	fi
	;;
esac
[ $fancy = no ] || printf '  %shttps://deck.usrutils.org%s\n\n' "$dim" "$reset"
