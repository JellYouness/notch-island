defaults write com.apple.universalaccess reduceTransparency -bool false; defaults read com.apple.universalaccess reduceTransparency
/tmp/player empty & pid=$!; sleep 1.5; memory "of an empty window"; kill $pid
/tmp/player stage & stage=$!; sleep 1
files="\"$PWD/crates/mac/icon.png\",\"$PWD/README.md\",\"/System/Applications/Calculator.app\",\"/etc/hosts\""
start plain "{\"look\":\"Dark glass\",\"shelf\":[$files],\"notes\":[{\"text\":\"Buy oranges\",\"done\":false}],\"calendars\":[{\"id\":1,\"name\":\"Old\",\"color\":0,\"off\":false,\"link\":\"https://example.com/secret.ics\"}],\"off\":[\"Focus timer\"]}"
grep -c secret /tmp/island-plain/settings.json; memory "just started"; sleep 2.5; memory "tidied"; detail | sed -n 5,16p
$hand "$C" "move 300 500" "shot 1-closed" "move $M 1" "wait 1" "shot 2-open" "copy Hello from the clipboard" "wait 1.2"
memory "open"
$hand "$C" "$(tab 1)" click "wait 1.5" "shot 4-shelf" "$(tab 2)" click "wait 0.7" "shot 5-clipboard" "wait 5" "$(tab 1)" click "wait 0.7" "shot 5b-shelf-later"
memory "shelf, clipboard"
$hand "$C" "$(tab 3)" click "wait 0.7" "shot 6-notes" "move $M 100" click "wait 0.4" "type Call the bank" "wait 0.3" "shot 7-writing" front "key 36" "wait 0.4" "shot 8-written" "key 53" "wait 0.2" "type z"
memory "notes"
$hand "$C" "$(tab 4)" click "wait 0.7" "shot 10-settings" "move $((M-60)) 58" click "wait 0.6" "shot 10b" "move $M 58" click "wait 0.6" "shot 10c" "move $((M+58)) 58" click "wait 0.6" "shot 10d" "move $((M+116)) 58" click "wait 0.6" "shot 10e"
memory "settings"
$hand "$C" "move 300 500" "wait 1" "shot 11-closed" "move $M 1" "right" "wait 0.6" "shot 12-menu" "key 53" "wait 0.3" "move 300 500" "wait 1" "type y"
echo "clicks beside the closed island:"
$hand "move $((M-45)) 12" click "move $((M)) 12" click "move 300 500" front
memory "after everything"; sleep 4; memory "4 s later"
detail | sed -n 5,16p; heap -s -H $pid | grep -A25 COUNT | cut -c1-100
stop; cat /tmp/island-plain/settings.json | tail -22
rm -rf /tmp/island-opened; open -n --env JAZEERA_NOTCH_FOLDER=/tmp/island-opened "target/mac/Jazeera Notch.app"; sleep 4
pid=$(pgrep -n jazeera-notch); memory "opened like a person does"; kill $pid
for look in "Clear glass" "Frosted glass" "Midnight"; do
    start look "{\"look\":\"$look\"}" JAZEERA_NOTCH_HOUSING=185x32
    $hand "$C" "move $M 1" "wait 1" "shot 20-$(echo $look | cut -c1-5)" "move 300 500"
    stop
done
kill $stage
