/tmp/player stage & stage=$!; sleep 1
echo "== dragging the island and files"
start manual '{"look":"Midnight, Notch, Manual, Show, Card, 0.5, 0"}'
$hand "$C" "move $M 1" "down" "drag 300 250" "wait 0.3" "shot 30-carried" "up" "wait 0.2" "move 300 500" "wait 0.8" "shot 31-dropped" "move 300 244" "wait 0.9" "shot 32-open-there"
stop; grep look /tmp/island-manual/settings.json
start shelf "{\"shelf\":[\"$PWD/README.md\"]}"
$hand "$C" "move 300 500" "down" "drag 340 480" "drag $M 1" "wait 0.8" "drag $((M+20)) 40" "wait 0.5" "shot 33-file-over" "up" "wait 1" "shot 34-file-dropped"
$hand "$(tab 2)" click "wait 0.8" "move $((M-110)) 85" "down" "drag $((M-150)) 300" "drag $((M-160)) 420" "wait 0.3" "up" "wait 0.8" "shot 35-taken-out"
stop; grep -A3 shelf /tmp/island-shelf/settings.json
echo "== notch with news"
/tmp/player & player=$!
start news '{}' JAZEERA_NOTCH_HOUSING=185x32; sleep 1.5
$hand "$C" "move 300 500" "shot 36-notch-music" "move $M 1" "wait 1" "shot 37-notch-music-open" "move $M 185" click "wait 0.7" "move $((M+67)) 185" click "wait 0.7" "move 300 500" "wait 1"
( sleep 4; top -l 2 -s 3 -pid $pid -stats pid,cpu | tail -1 )
memory "notch, music, closed"; kill $player; sleep 1; $hand "shot 38-music-gone"; stop
kill $stage
