#!/bin/bash
export SHOTS=$PWD/shots; mkdir -p "$SHOTS"; hand=/tmp/hand
all="crop 0 0 1024 768"
sw_vers; spctl --status; sudo spctl --global-enable; spctl --status
osascript -l JavaScript -e 'ObjC.import("AppKit"); const f=$.NSScreen.mainScreen.frame.size; f.width+" "+f.height+" x"+$.NSScreen.mainScreen.backingScaleFactor'
$hand "$all" "shot 0-desktop"
cd ~/Downloads && curl -sL https://jazeera.jellyouness.com/download/mac -o jazeera-notch-0.8.1-mac.zip
xattr -w com.apple.quarantine "0083;$(printf %x $(date +%s));Safari;$(uuidgen)" jazeera-notch-0.8.1-mac.zip
open jazeera-notch-0.8.1-mac.zip; sleep 4
open ~/Downloads; sleep 3; $hand "$all" "shot 1-folder"
xattr -l "Jazeera Notch.app"; spctl -a -vv "Jazeera Notch.app"
open "Jazeera Notch.app"; sleep 6; $hand "$all" "shot 2-open"
