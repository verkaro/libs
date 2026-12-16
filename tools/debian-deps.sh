#!/usr/bin/env bash
# Debian 13 packages the two families and libs use, beyond the basics: what a new laptop turned
# out to lack (2026-12-15).
#
#   tools/debian-deps.sh            what's installed and what's missing; changes nothing
#   tools/debian-deps.sh install    installs the missing ones (asks for sudo)
#
# Not listed, as that laptop had them: gcc, git, golang-go, libjack-jackd2-dev, jackd2,
# console-setup-linux, sway, foot, falkon, flac, sox, ffmpeg, python3-pil. Rust is from rustup.
set -euo pipefail

# package | what needs it
PACKAGES=(
    # Tools and tests: without these a feature doesn't work, or a test fails or is skipped.
    "rsync|sash: does its copying"
    "xorriso|discvault: makes, burns and reads disc images"
    "par2|discvault: recovery data"
    "gddrescue|discvault: ddrescue, for reading damaged discs"
    "lua5.3|brr: its test runs the Ardour markers script"
    "xfonts-terminus|libs ui-paint: the X11 Terminus fonts"
    "wl-clipboard|crf's rita: copy and paste under sway"
    "grim|sway-try: headless.sh takes pictures with it"
    "linuxptp|AES67.md: the PTP clock"
    "ethtool|AES67.md: the network card's timestamping"

    # For the work itself: no tool calls these.
    "build-essential|make and g++; discvault's make-tools.sh needs make"
    "gdb|rust-gdb is only a wrapper around it"
    "strace|what a server or panel is doing"
    "sqlite3|a look inside lede's catalog"
    "jq|callboard's logs and the --json outputs"
    "shellcheck|the families' shell scripts"
    "ripgrep|search that skips target/"
)

installed() {
    [ "$(dpkg-query -W -f='${db:Status-Status}' "$1" 2>/dev/null)" = installed ]
}

missing=()
for entry in "${PACKAGES[@]}"; do
    name=${entry%%|*}
    if installed "$name"; then
        state=ok
    else
        state=MISSING
        missing+=("$name")
    fi
    printf '%-8s %-18s %s\n' "$state" "$name" "${entry#*|}"
done

echo
if [ ${#missing[@]} -eq 0 ]; then
    echo "All ${#PACKAGES[@]} are installed."
    exit 0
fi

case "${1:-}" in
    install)
        sudo apt-get update
        sudo apt-get install "${missing[@]}"
        ;;
    "")
        echo "${#missing[@]} missing. To install them: $0 install"
        ;;
    *)
        echo "usage: $0 [install]" >&2
        exit 2
        ;;
esac
