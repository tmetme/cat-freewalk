#!/bin/bash
# Build from this checkout. Use CC_SIGN_IDENTITY="Developer ID Application: …" for distribution.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
version=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json,sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="cat-app"))')
target=aarch64-apple-darwin
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target/macos-package}"
export CARGO_PROFILE_RELEASE_STRIP=symbols
export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$root=/src --remap-path-prefix=$HOME=/local"
cargo build --release --locked --target "$target" -p cat-app
binary="$CARGO_TARGET_DIR/$target/release/cat-cursor"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/image/Custom Cursor.app"
resources="$app/Contents/Resources"
mkdir -p "$resources" "$app/Contents/MacOS" "$work/CC.iconset" "$root/dist"
ln -s /Applications "$work/image/Applications"
install -m 755 "$binary" "$app/Contents/MacOS/cat-cursor"
xcrun swift scripts/macos/icon.swift assets/custom-cursor.png "$work/CC.iconset"
iconutil -c icns "$work/CC.iconset" -o "$resources/CC.icns"
cp LICENSE "$resources/"
cp config.example.toml "$resources/"
short=${version%%[-+]*}
min_os=$(otool -l "$binary" | awk '/minos/ {print $2; exit}')
test -n "$min_os"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIdentifier</key><string>wang.neko-tail.cc</string>
    <key>CFBundleName</key><string>Custom Cursor</string>
    <key>CFBundleDisplayName</key><string>Custom Cursor</string>
    <key>CFBundleExecutable</key><string>cat-cursor</string>
    <key>CFBundleIconFile</key><string>CC.icns</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleShortVersionString</key><string>$short</string>
    <key>CFBundleVersion</key><string>$short</string>
    <key>CCVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$min_os</string>
    <key>LSUIElement</key><true/>
    <key>LSMultipleInstancesProhibited</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
sign=(--sign "${CC_SIGN_IDENTITY:--}")
if [[ "${CC_SIGN_IDENTITY:--}" != "-" ]]; then sign+=(--timestamp); fi
codesign --force --options runtime "${sign[@]}" "$app"
codesign --verify --deep --strict "$app"
dmg="cat-cursor-v$version-macos-arm64.dmg"
hdiutil create -fs HFS+ -format UDZO -volname "Custom Cursor" -srcfolder "$work/image" "$work/$dmg"
codesign "${sign[@]}" --identifier wang.neko-tail.cc.dmg "$work/$dmg"
codesign --verify --strict "$work/$dmg"
scripts/macos/check-dmg.sh "$work/$dmg"
mv "$work/$dmg" "dist/$dmg"
(cd dist && shasum -a 256 "$dmg")
