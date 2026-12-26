#!/bin/sh
# Puts a Mac build and its description into a checkout of the updates branch.
# Usage: crates/mac/publish.sh <checkout> <jazeera-notch-x.y.z-mac.zip> "What is new"
set -eu
to=$1
file=$(basename "$2")
version=$(echo "$file" | sed -n 's/^jazeera-notch-\(.*\)-mac\.zip$/\1/p')
[ -n "$version" ] || { echo "not a Mac build: $2"; exit 1; }
rm -f "$to"/jazeera-notch-*-mac.zip
cp "$2" "$to/$file"
VERSION=$version FILE=$file NOTES=$3 TO=$to python3 - > "$to/latest-mac.json" <<'PY'
import hashlib, json, os
e = os.environ
sha = hashlib.sha256(open(f"{e['TO']}/{e['FILE']}", "rb").read()).hexdigest()
print(json.dumps({"version": e["VERSION"], "file": e["FILE"], "sha256": sha, "notes": e["NOTES"]}, indent=2))
PY
echo "Ready in $to: $file"
