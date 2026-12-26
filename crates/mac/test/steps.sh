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
