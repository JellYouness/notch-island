start plain '{"notes":[{"text":"Buy oranges","done":false}]}'
memory "just started"
detail
$hand "$C" "move 300 500" "wait 0.3" "shot 1-closed" "move $M 6" "wait 1" "shot 2-open" "move 300 500" "wait 1" "shot 3-closed-again" front
memory "after opening once"
$hand "$C" "copy Hello from the clipboard" "wait 1.2" "shot 4-copied" "move $M 6" "right" "wait 0.6" "shot 5-menu" "key 53" "wait 0.3" "move 300 500" "wait 1"
memory "after the menu"; sleep 5; memory "5 s later"
stop
start notch '{}' JAZEERA_NOTCH_HOUSING=185x32
$hand "$C" "move 300 500" "shot 6-notch-closed" "copy hi" "wait 1.1" "shot 7-notch-news" "move $M 6" "wait 1" "shot 8-notch-open" "move 300 500" "wait 1"
memory "notch"
stop
# Music
/tmp/player & player=$!
start music '{}'
sleep 1.5
$hand "$C" "move 300 500" "shot 10-music-closed" "move $M 6" "wait 1" "shot 11-music-open"
memory "music"; ps -axo pid,rss,command | grep -i "[p]erl"
kill $player; stop
dylib="$PWD/target/mac/Jazeera Notch.app/Contents/Frameworks/libmusic.dylib"
lipo -archs /usr/bin/perl "$dylib"
( sleep 3 ) | /usr/bin/perl -e "$(sed -n 's/^const LOADER: &str = "\(.*\)";/\1/p' crates/mac/src/music.rs | sed 's/\\"/"/g;s/\\\\/\\/g')" "$dylib" | head -c 300 | xxd | head -8
# Claude
export HOME_BEFORE=$HOME
start claude '{}'
ask() { echo "$1" | JAZEERA_NOTCH_FOLDER=/tmp/island-claude "$app" $hookarg 2>&1 | sed "s/^/hook said: /"; }
hookarg=$(sed -n 's/.*HOOK_ARG: &str = "\(.*\)";/\1/p' crates/core/src/claude.rs)
ask '{"hook_event_name":"PermissionRequest","session_id":"s1","cwd":"/tmp/shop","tool_name":"Bash","tool_input":{"command":"npm run build","description":"Build the shop"},"permission_suggestions":[]}' &
sleep 1.2
$hand "$C" "move 300 500" "wait 0.3" "shot 20-claude" "key 16 786432" "wait 0.6" "shot 21-claude-answered"
wait %- 2>/dev/null
memory "claude"
stop
