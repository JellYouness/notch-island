defaults write com.apple.universalaccess reduceTransparency -bool false; defaults read com.apple.universalaccess reduceTransparency
/tmp/player empty & pid=$!; sleep 1.5; memory "of an empty window"; kill $pid
/tmp/player stage & stage=$!; sleep 1
files="\"$PWD/crates/mac/icon.png\",\"$PWD/README.md\",\"/System/Applications/Calculator.app\",\"/etc/hosts\""
start plain "{\"look\":\"Dark glass\",\"shelf\":[$files],\"notes\":[{\"text\":\"Buy oranges\",\"done\":false}]}"
memory "just started"; sleep 2.5; memory "tidied"; detail | sed -n 5,16p
$hand "$C" "move 300 500" "shot 1-closed" "move $M 1" "wait 1" "shot 2-open" "copy Hello from the clipboard" "wait 1.2"
memory "open"
$hand "$C" "$(tab 1)" click "wait 0.7" "shot 3-calendar" "$(tab 2)" click "wait 1.5" "shot 4-shelf" "$(tab 3)" click "wait 0.7" "shot 5-clipboard"
$hand "$C" "$(tab 4)" click "wait 0.7" "shot 6-notes" "move $M 80" click "wait 0.4" "type Call the bank" "wait 0.3" "shot 7-writing" front "key 36" "wait 0.4" "shot 8-written" "key 53" "wait 0.2" "type z"
$hand "$C" "$(tab 5)" click "wait 0.7" "shot 9-focus" "$(tab 6)" click "wait 0.7" "shot 10-settings"
$hand "$C" "move 300 500" "wait 1" "shot 11-closed" "move $M 1" "right" "wait 0.6" "shot 12-menu" "key 53" "wait 0.3" "move 300 500" "wait 1" "type y"
echo "clicks beside the closed island:"
$hand "move $((M-45)) 12" click "move $((M)) 12" click "move 300 500" front
memory "after everything"; sleep 4; memory "4 s later"
detail | sed -n 5,16p
stop; cat /tmp/island-plain/settings.json | tail -22
start magazines "{}" MallocMaxMagazines=1; sleep 2.5; memory "one magazine"; stop
start nano "{}" MallocNanoZone=0; sleep 2.5; memory "no nano"; stop
for look in "Clear glass" "Frosted glass" "Midnight"; do
    start look "{\"look\":\"$look\"}" JAZEERA_NOTCH_HOUSING=185x32
    $hand "$C" "move $M 1" "wait 1" "shot 20-$(echo $look | cut -c1-5)" "move 300 500"
    stop
done
kill $stage
