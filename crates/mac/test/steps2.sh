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
echo "== first start from a download, then login item and Claude"
mkdir -p ~/.claude; echo '{"model":"opus"}' > ~/.claude/settings.json
rm -rf /tmp/dl; mkdir /tmp/dl; ditto "target/mac/Jazeera Notch.app" "/tmp/dl/Jazeera Notch.app"
unset JAZEERA_NOTCH_FOLDER; rm -rf ~/Library/Application\ Support/Jazeera\ Notch
open "/tmp/dl/Jazeera Notch.app"; sleep 2; $hand "crop 0 0 1024 768" "shot 40-move" "key 36" "wait 4"; ls -d /Applications/Jaz*; pgrep -fl jazeera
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
echo "== update"
mkdir -p /tmp/feed; cd /tmp/feed
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -keyout k.pem -out c.pem -subj /CN=localhost -addext subjectAltName=DNS:localhost 2>/dev/null
python3 -c "
import http.server, ssl
s = http.server.HTTPServer(('localhost', 8443), http.server.SimpleHTTPRequestHandler)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain('c.pem', 'k.pem'); s.socket = c.wrap_socket(s.socket, server_side=True); s.serve_forever()" 2>/dev/null & server=$!
cd - > /dev/null
cp target/mac/*.zip /tmp/jazeera-notch-9.0.0-mac.zip
crates/mac/publish.sh /tmp/feed /tmp/jazeera-notch-9.0.0-mac.zip "Everything is better" 2>&1 | tail -1 || true
MACOSX_DEPLOYMENT_TARGET=14.0 NOTCH_ISLAND_FEED=https://localhost:8443 cargo build --release -p jazeera-notch-mac --target aarch64-apple-darwin --target-dir target/feed 2>&1 | tail -1
rm -rf /tmp/up; mkdir /tmp/up; ditto "target/mac/Jazeera Notch.app" "/tmp/up/Jazeera Notch.app"
cp target/feed/aarch64-apple-darwin/release/jazeera-notch "/tmp/up/Jazeera Notch.app/Contents/MacOS/"
codesign --force --sign - "/tmp/up/Jazeera Notch.app"
stat -f "%i %z" "/tmp/up/Jazeera Notch.app/Contents/MacOS/jazeera-notch"
rm -rf /tmp/island-up; export JAZEERA_NOTCH_FOLDER=/tmp/island-up CURL_CA_BUNDLE=/tmp/feed/c.pem
"/tmp/up/Jazeera Notch.app/Contents/MacOS/jazeera-notch" & sleep 3
$hand "$C" "move 300 500" "shot 50-update-news" "move $M 1" right "wait 0.6" "shot 51-menu" "move $((M+60)) 128" click "crop 0 0 1024 768" "wait 1.5" "shot 52-offer" "key 36" "wait 7" "$C" "shot 53-updated"
stat -f "%i %z" "/tmp/up/Jazeera Notch.app/Contents/MacOS/jazeera-notch"; pgrep -fl jazeera; ls -a /tmp/up
pkill jazeera-notch; kill $server $stage
