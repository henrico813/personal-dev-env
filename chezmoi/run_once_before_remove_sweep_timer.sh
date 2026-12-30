#!/bin/sh
# Stops and disables pde-sweep.timer on a PC that an older full install set
# up. It runs before chezmoi deletes the unit files that .chezmoiremove lists,
# since systemctl needs them to disable the timer.
set -eu

user_unit_dir="$HOME/.config/systemd/user"
if [ ! -e "$user_unit_dir/pde-sweep.timer" ]; then
    exit 0
fi

# systemctl --user works only while a systemd user manager runs, which
# Docker smoke tests lack.
if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    # The timer stops first, so systemctl does not warn that it can still
    # start the service.
    if ! systemctl --user disable --now pde-sweep.timer; then
        echo "WARNING: could not stop pde-sweep.timer; log out and back in to stop it." >&2
    fi
    systemctl --user stop pde-sweep.service || true
    systemctl --user daemon-reload || true
    systemctl --user reset-failed pde-sweep.service >/dev/null 2>&1 || true
fi

# Without a user manager, systemctl cannot disable the timer, so delete the
# link that starts it at login. A link left behind would point at nothing.
rm -f "$user_unit_dir/timers.target.wants/pde-sweep.timer"
