#!/bin/bash
# Mount the disk image, copy the app as a user would, start it and take a screenshot.
set -euo pipefail
mkdir -p out/smoke
hdiutil attach out/release/*.dmg -mountpoint /tmp/dmg -nobrowse -quiet
APP=$(ls -d /tmp/dmg/*.app); NAME=$(basename "$APP" .app)
cp -R "$APP" /Applications/; hdiutil detach /tmp/dmg -quiet
codesign --verify --deep --strict "/Applications/$NAME.app"
codesign -d -r- "/Applications/$NAME.app" 2>&1 | tail -2
BIN=$(defaults read "/Applications/$NAME.app/Contents/Info" CFBundleExecutable)
lipo -archs "/Applications/$NAME.app/Contents/MacOS/$BIN"
open "/Applications/$NAME.app"
sleep 20
screencapture -x out/smoke/screen.png || true
pgrep -f "/Applications/$NAME.app/Contents/MacOS/$BIN" || { echo "the app is not running"; exit 1; }
