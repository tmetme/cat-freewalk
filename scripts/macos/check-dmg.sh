#!/bin/bash
# Exercise the install path without touching the user's Applications directory.
set -euo pipefail
image="${1:?usage: check-dmg.sh /path/to/image.dmg}"
dir=$(mktemp -d)
mounted=false
cleanup() {
    if "$mounted"; then hdiutil detach "$dir/volume" -quiet; fi
    rm -rf "$dir"
}
trap cleanup EXIT
hdiutil verify "$image" -quiet
hdiutil attach "$image" -mountpoint "$dir/volume" -nobrowse -noautoopen -readonly -quiet
mounted=true
test "$(readlink "$dir/volume/Applications")" = /Applications
app="$dir/Custom Cursor.app"
ditto "$dir/volume/Custom Cursor.app" "$app"
hdiutil detach "$dir/volume" -quiet
mounted=false
codesign --verify --strict --deep --verbose=2 "$app"
plist="$app/Contents/Info.plist"
get_key() { plutil -extract "$1" raw -o - "$plist"; }
test "$(get_key CFBundleIdentifier)" = wang.neko-tail.cc
test "$(get_key CFBundleExecutable)" = cat-cursor
test "$(get_key LSUIElement)" = true
test "$(get_key LSMultipleInstancesProhibited)" = true
test -s "$app/Contents/Resources/$(get_key CFBundleIconFile)"
bin="$app/Contents/MacOS/cat-cursor"
test -x "$bin"
test "$(lipo -archs "$bin")" = arm64
mkdir "$dir/home"
(cd "$dir" && HOME="$dir/home" "$bin" --help >help.txt)
grep -q 'Custom Cursor' "$dir/help.txt"
grep -q -- '--check-update' "$dir/help.txt"
echo "Verified Custom Cursor $(get_key CCVersion) for Apple silicon"
