#!/bin/sh
# Builds "Jazeera Notch.app" and its zip for both kinds of Mac. Run it on a Mac.
# Usage: crates/mac/bundle.sh [identity to sign with]
set -eu
cd "$(dirname "$0")/../.."
identity=${1:--}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
export MACOSX_DEPLOYMENT_TARGET=14.0
arm=aarch64-apple-darwin
intel=x86_64-apple-darwin
rustup target add $arm $intel
cargo build --locked --release -p jazeera-notch-mac -p jazeera-notch-music --target $arm --target $intel

out=target/mac
app="$out/Jazeera Notch.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources" "$out/icon.iconset"
sed "s/VERSION/$version/" crates/mac/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
lipo -create "target/$arm/release/jazeera-notch" "target/$intel/release/jazeera-notch" \
    -output "$app/Contents/MacOS/jazeera-notch"
lipo -create "target/$arm/release/libmusic.dylib" "target/$intel/release/libmusic.dylib" \
    -output "$app/Contents/Frameworks/libmusic.dylib"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z $size $size crates/mac/icon.png --out "$out/icon.iconset/icon_${size}x$size.png" > /dev/null
    sips -z $double $double crates/mac/icon.png --out "$out/icon.iconset/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$out/icon.iconset" -o "$app/Contents/Resources/icon.icns"

# From the inside out.
codesign --force --sign "$identity" --options runtime --timestamp=none "$app/Contents/Frameworks/libmusic.dylib"
codesign --force --sign "$identity" --options runtime --timestamp=none "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" "$out/jazeera-notch-$version-mac.zip"
echo "Ready: $app and jazeera-notch-$version-mac.zip"
