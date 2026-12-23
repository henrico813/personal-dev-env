#!/usr/bin/env bash
# Checks the desktop configs and scripts in chezmoi/ without a display. It
# needs i3-wm and shellcheck from apt.
set -euo pipefail

SOURCE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../chezmoi" && pwd)"
home="$(mktemp -d)"
trap 'rm -rf "$home"' EXIT

# The config includes ~/.config/i3/local.conf, so both go in a scratch HOME.
mkdir -p "$home/.config/i3"
cp "$SOURCE/dot_config/i3/config" "$home/.config/i3/config"
cp "$SOURCE/dot_config/i3/create_local.conf" "$home/.config/i3/local.conf"
HOME="$home" i3 -C -c "$home/.config/i3/config"

# Syntax errors fail shellcheck too. polypomo is Python and is skipped.
scripts=()
while IFS= read -r -d '' script; do
	if head -n 1 "$script" | grep -q bash; then
		scripts+=("$script")
	fi
done < <(find "$SOURCE/dot_config/pde-desktop" "$SOURCE/dot_config/i3" "$SOURCE/dot_config/polybar" \
	-type f -name 'executable_*' -print0)
shellcheck "${scripts[@]}"

# rofi passes text typed in the Super+q menu that matches no row to
# desktop-menu.sh as ROFI_RETV 2, and the script runs it. The typed command
# writes to a pipe and blocks there until this check reads it. The script
# must return while the command still runs, or rofi would wait for it, so
# a time limit fails a script that waits.
mkfifo "$home/typed-command-ran"
if ! ROFI_RETV=2 timeout 5 bash "$SOURCE/dot_config/i3/scripts/executable_desktop-menu.sh" \
	"echo ran > '$home/typed-command-ran'" >/dev/null; then
	echo "desktop-menu.sh failed or waited for a typed command" >&2
	exit 1
fi
if ! timeout 5 cat "$home/typed-command-ran" >/dev/null; then
	echo "desktop-menu.sh did not run a typed command" >&2
	exit 1
fi
