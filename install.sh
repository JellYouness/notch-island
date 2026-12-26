#!/bin/sh
# Puts Jazeera Notch into ~/.local/bin and starts it. It adds itself to the menu.
# Usage: ./install.sh [program]
set -eu
feed=${NOTCH_ISLAND_FEED:-https://raw.githubusercontent.com/JellYouness/notch-island/updates}
place=$HOME/.local/bin/jazeera-notch
mkdir -p "$HOME/.local/bin"
new=$place.new
trap 'rm -f "$new"' EXIT

if [ $# -gt 0 ]; then
    cp "$1" "$new"
else
    case $(uname -m) in
        x86_64) list=latest-linux.json ;;
        *) echo "There is no version for this computer yet ($(uname -m))." >&2; exit 1 ;;
    esac
    about=$(curl -fsSL "$feed/$list") || { echo "Could not find a Linux version to download." >&2; exit 1; }
    value() { printf '%s' "$about" | sed -n "s/.*\"$1\": *\"\([^\"]*\)\".*/\1/p"; }
    curl -fL --progress-bar "$feed/$(value file)" -o "$new"
    echo "$(value sha256)  $new" | sha256sum -c --quiet
fi

chmod 755 "$new"
mv "$new" "$place"
if pgrep -xu "$(id -u)" jazeera-notch > /dev/null; then
    echo "Installed. Quit the island that is running (right-click it), then start it again from the menu."
else
    nohup "$place" > /dev/null 2>&1 &
    echo "Installed in $place and started. Point at the middle of the top edge of the screen."
fi
