/tmp/player stage & stage=$!; sleep 1
echo "== first start from a download, then login item and Claude"
mkdir -p ~/.claude; echo '{"model":"opus"}' > ~/.claude/settings.json
rm -rf /tmp/dl; mkdir /tmp/dl; ditto "target/mac/Jazeera Notch.app" "/tmp/dl/Jazeera Notch.app"
unset JAZEERA_NOTCH_FOLDER; rm -rf ~/Library/Application\ Support/Jazeera\ Notch
open "/tmp/dl/Jazeera Notch.app"; sleep 2; $hand "crop 0 0 1024 768" "shot 40-move" "move 571 346" click "wait 5"; ls -d /Applications/Jaz*; pgrep -fl jazeera
$hand "$C" "move $M 1" "wait 1" "$(tab 6)" click "wait 0.6" "move $((M+116)) 58" click "wait 0.6" "move $((M+136)) 158" click "wait 1.5" "shot 41-login" "move $((M+58)) 58" click "wait 0.6" "move $M 109" click "wait 0.7" "shot 42-profiles" "move $M 139" click "wait 0.7" "shot 43-connected" "move $((M-160)) 100" click "wait 0.6" "move $M 155" click "wait 0.6" "move $M 139" click "wait 0.6" "shot 44-codex" "move 300 500" "wait 1"
cat ~/.claude/settings.json | head -24; cat ~/.codex/hooks.json | head -16
python3 - <<'P' &
import json, os, subprocess
ask = json.dumps({"hook_event_name": "PermissionRequest", "session_id": "s", "cwd": "/tmp/shop", "tool_name": "Bash", "tool_input": {"command": "ls"}})
def hook(file):
    return json.load(open(os.path.expanduser(file)))["hooks"]["PermissionRequest"][0]["hooks"][0]
h = hook("~/.claude/settings.json")
for name, cmd, shell in (("claude", [h["command"], *h.get("args", [])], False), ("codex", hook("~/.codex/hooks.json")["command"], True)):
    r = subprocess.run(cmd, shell=shell, input=ask, capture_output=True, text=True, timeout=20)
    print(name, "hook:", r.stdout.strip(), r.stderr.strip(), flush=True)
P
sleep 1.5; $hand "move $((M+80)) 130" "wait 0.3" "shot 45-claude-card" click "wait 1.5" "shot 46-codex-card" "key 45 786432" "wait 0.7"
pkill jazeera-notch
kill $stage
