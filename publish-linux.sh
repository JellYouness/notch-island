#!/bin/sh
# Puts the Linux release build and its description into a checkout of the updates branch.
# Usage: ./publish-linux.sh <checkout> "What is new"
set -eu
cd "$(dirname "$0")"
to=$1
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
file="jazeera-notch-$version-linux-x86_64"
rm -f "$to"/jazeera-notch-*-linux-x86_64
cp target/x86_64-unknown-linux-musl/release/jazeera-notch "$to/$file"
VERSION=$version FILE=$file NOTES=$2 SHA=$(sha256sum "$to/$file" | cut -d' ' -f1) python3 - > "$to/latest-linux.json" <<'PY'
import json, os
e = os.environ
print(json.dumps({"version": e["VERSION"], "file": e["FILE"], "sha256": e["SHA"], "notes": e["NOTES"]}, indent=2))
PY
echo "Ready in $to: $file"
