#!/usr/bin/env bash
# Usage: ./test-kde.sh <mode> [seconds] [x,y]   (x,y = panel position, default 40,40)
# KDE Plasma (Wayland) check: starts the overlay in <mode>, plays a fullscreen test pattern in mpv,
# makes mpv the *active* window via a KWin script (KWin lifts active fullscreen windows above
# keep-above windows), then saves a full-screen screenshot to out/<mode>.png.
set -euo pipefail
mode=${1:?usage: test-kde.sh <native|x11|x11-tooltip|x11-override|layer> [seconds]}
hold=${2:-2}
here=$(cd "$(dirname "$0")" && pwd)
out="$here/out"
mkdir -p "$out"
bin="$here/target/debug/overlay-spike"
qdbus=$(command -v qdbus6 || command -v qdbus)

# SPIKE_ARGS: extra app arguments, e.g. SPIKE_ARGS="--selftest-move 1400,100"
# shellcheck disable=SC2086
"$bin" --mode "$mode" --pos "${3:-40,40}" ${SPIKE_ARGS:-} >"$out/$mode.log" 2>&1 &
overlay=$!
mpv=
trap 'kill $overlay ${mpv:-} 2>/dev/null || true' EXIT
sleep 2

mpv --fs --no-terminal --title=wf-test-video 'av://lavfi:testsrc2=size=1920x1080:rate=30' &
mpv=$!
sleep 3

js=$(mktemp --suffix=.js)
cat >"$js" <<'EOF'
for (const w of workspace.windowList()) {
  if (w.resourceClass == "mpv") {
    workspace.activeWindow = w;
    print("wf-spike: mpv active=" + w.active + " fullScreen=" + w.fullScreen);
  } else if (w.caption.indexOf("WattForge overlay") >= 0) {
    print("wf-spike: overlay managed keepAbove=" + w.keepAbove + " popup=" + w.popupWindow +
          " tooltip=" + w.tooltip + " layerShell=" + (w.resourceClass == "") );
  }
}
EOF
id=$("$qdbus" org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$js" "wf-spike-$$")
"$qdbus" org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.run >/dev/null
sleep "$hold"
spectacle -b -n -f -o "$out/$mode.png"
sleep 1
"$qdbus" org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.stop >/dev/null || true
rm -f "$js"
journalctl --user --since "-30s" -g 'wf-spike' -o cat 2>/dev/null | tail -4 || true
echo "screenshot: $out/$mode.png"
