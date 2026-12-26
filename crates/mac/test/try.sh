#!/bin/bash
# Tries the packaged app and leaves pictures in $SHOTS.
cd "$(dirname "$0")/../../.."
export SHOTS=${SHOTS:-/tmp/shots}
mkdir -p "$SHOTS"
app="$PWD/target/mac/Jazeera Notch.app/Contents/MacOS/jazeera-notch"
hand=/tmp/hand
start() { # name, settings, more environment
    export JAZEERA_NOTCH_FOLDER=/tmp/island-$1
    rm -rf "$JAZEERA_NOTCH_FOLDER"; mkdir -p "$JAZEERA_NOTCH_FOLDER"
    echo "$2" > "$JAZEERA_NOTCH_FOLDER/settings.json"
    # As Info.plist has it when the app is opened the usual way.
    env MallocSpaceEfficient=1 ${3:-A=b} "$app" 2>&1 & pid=$!
    sleep 2
}
memory() { echo "memory $1: $(footprint -p $pid 2>/dev/null | grep -m1 -i 'footprint:')  cpu $(ps -o time= -p $pid)"; }
detail() { footprint -p $pid | head -45; }
tab() { echo "move $((M - 151 + 36 * $1)) 22"; }
stop() { kill -0 $pid && kill $pid; wait $pid; echo "ended with $?"; }

W=$(osascript -l JavaScript -e 'ObjC.import("AppKit"); const f=$.NSScreen.mainScreen.frame.size; f.width+" "+f.height+" x"+$.NSScreen.mainScreen.backingScaleFactor')
echo "screen $W"
M=$(( ${W%% *} / 2 ))
C="crop $((M-360)) 0 720 400"
for steps in ${@:-pages moving first update}; do source crates/mac/test/$steps.sh; done
