/tmp/player stage & stage=$!; sleep 1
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
