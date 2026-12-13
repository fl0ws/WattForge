#!/bin/sh
# Run by WattForge (update.rs) with a downloaded, signature-checked release package unpacked in $1:
# swaps in the new kiosk files and binary, runs install.sh, restarts the session. Log: /tmp/wf-update.log
set -e
PKG=$1
REPO=$HOME/WattForge
echo "[update] $(date) installing $(cat "$PKG/VERSION") from $PKG"
# Kiosk files: replace the folder in one move (a half-copied folder is never what runs).
rm -rf "$REPO/kiosk.new" "$REPO/kiosk.old"
cp -r "$PKG/kiosk" "$REPO/kiosk.new"
[ -d "$REPO/kiosk" ] && mv "$REPO/kiosk" "$REPO/kiosk.old"
mv "$REPO/kiosk.new" "$REPO/kiosk"
# The binary start.sh runs: rename over the running one (it keeps running until the restart).
mkdir -p "$REPO/app/target/release"
install -m 755 "$PKG/wattforge" "$REPO/app/target/release/.wattforge.new"
mv "$REPO/app/target/release/.wattforge.new" "$REPO/app/target/release/wattforge"
sh "$REPO/kiosk/pi/install.sh"
echo "[update] done, restarting the session"
sudo systemctl restart greetd
