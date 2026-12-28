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
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
ui() { limit 25 osascript -e "tell application \"System Events\" to tell process \"$1\"
set out to \"\"
repeat with e in (entire contents of window 1)
try
set p to position of e
set z to size of e
set out to out & (role of e) & \" | \" & (name of e) & \" | \" & (description of e) & \" | \" & (item 1 of p) & \",\" & (item 2 of p) & \" \" & (item 1 of z) & \"x\" & (item 2 of z) & linefeed
end try
end repeat
return out
end tell" 2>&1 | head -60; }
wins() { limit 15 osascript -e 'tell application "System Events" to get {name, position, size} of windows of (every process whose visible is true or name is "CoreServicesUIAgent" or name is "SecurityAgent")' 2>&1; }
press() { echo "press $2 in $1"; limit 20 osascript -e "tell application \"System Events\" to tell process \"$1\" to click (first button of window 1 whose name is \"$2\")" 2>&1; }
osascript -e 'tell application "Finder" to close every window'
(open "Jazeera Notch.app" &) ; sleep 7; $hand "$all" "shot 2-blocked"; wins; ui CoreServicesUIAgent
press CoreServicesUIAgent Done; sleep 2; $hand "$all" "shot 3-done"
(open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security" &); sleep 8
$hand "$all" "shot 4-settings"; wins
$hand "move 700 500" "scroll -60" "wait 2" "$all" "shot 5-scrolled"
ui "System Settings" | grep -iE "button|anyway|blocked|jazeera"
P=$(limit 40 osascript -e 'tell application "System Events" to tell process "System Settings"
repeat with e in (entire contents of window 1)
try
if (role of e) is "AXButton" and ((name of e) contains "Open Anyway" or (description of e) contains "Open Anyway") then
set p to position of e
set z to size of e
return ((item 1 of p) + (item 1 of z) div 2) & " " & ((item 2 of p) + (item 2 of z) div 2)
end if
end try
end repeat
end tell' 2>&1 | tr -d ','); echo "open anyway at: $P"
sudo dscl . -passwd /Users/$(whoami) "" "shots-only" 2>&1 | head -2
case "$P" in [0-9]*) $hand "move $P" "click" "wait 4" "$all" "shot 6-anyway"; wins; ui CoreServicesUIAgent
press CoreServicesUIAgent "Open Anyway"; sleep 4; $hand "$all" "shot 7-password"; wins;; esac
osascript -e 'tell application "System Settings" to quit' & sleep 2
xattr -d com.apple.quarantine "Jazeera Notch.app"; (open "Jazeera Notch.app" &); sleep 6
$hand "$all" "shot 8-move"; wins
