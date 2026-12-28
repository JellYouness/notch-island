#!/bin/sh
# Puts the release build and its description into a checkout of the updates branch.
# Usage: ./publish.sh <checkout> "What is new"
set -eu
cd "$(dirname "$0")"
to=$1
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
file="jazeera-notch-$version.exe"
rm -f "$to"/notch-island-*.exe "$to"/jazeera-notch-*.exe
cp target/x86_64-pc-windows-gnu/release/jazeera-notch.exe "$to/$file"
cp LICENSE THIRD-PARTY.txt "$to"
VERSION=$version FILE=$file NOTES=$2 SHA=$(sha256sum "$to/$file" | cut -d' ' -f1) python3 - > "$to/latest.json" <<'PY'
import json, os
e = os.environ
print(json.dumps({"version": e["VERSION"], "file": e["FILE"], "sha256": e["SHA"], "notes": e["NOTES"]}, indent=2))
PY
echo "Ready in $to: $file"
