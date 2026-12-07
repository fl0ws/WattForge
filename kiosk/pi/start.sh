#!/bin/sh
# Inside sway: WattForge OS (its service wfos.py, the home screen in Chromium, its bottom-left corner)
# and WattForge on top (bottom-right).

# A previous session's copy of this script (and its WattForge) can outlive sway: clear them out,
# or every session restart stacks another WattForge on top.
# (Exact command lines only: a looser pattern also hits e.g. an SSH command that mentions this file.)
for p in $(pgrep -fx "/bin/sh /home/thomas/kiosk/start.sh|sh -c /home/thomas/kiosk/start.sh"); do
  [ "$p" != "$$" ] && [ "$p" != "$PPID" ] && kill "$p" 2>/dev/null
done
pkill -x wattforge; pkill -x squeekboard; pkill -f "^python3 /home/thomas/wfos/(wfos|oscorner).py"

# Tell D-Bus/systemd which display this session has (sway's stock config does this, ours doesn't).
# Without it xdg-desktop-portal's GTK backend can't start, and every GTK app (WattForge,
# Chromium) waits 25 s for the portal at startup. Stop a portal stuck from an earlier session.
dbus-update-activation-environment --systemd DISPLAY WAYLAND_DISPLAY SWAYSOCK XDG_CURRENT_DESKTOP=sway
systemctl --user stop xdg-desktop-portal xdg-desktop-portal-gtk 2>/dev/null
# Sound (volume, Bluetooth headsets) goes through PipeWire.
systemctl --user start pipewire pipewire-pulse wireplumber 2>/dev/null

# WattForge OS service: the home screen and its actions (http://127.0.0.1:8770).
python3 /home/thomas/wfos/wfos.py > /tmp/wfos.log 2>&1 &

# On-screen keyboard: pops up when a text field gets focus (Wayland text-input-v3 ->
# sway's input-method relay -> squeekboard), hides again when it loses it. This needs the
# focus to stay on Chromium: WattForge's windows never take it (overlay.rs, make_unmanaged).
# Layouts: Danish first (ae, oe, aa), US second; the globe key switches.
gsettings set org.gnome.desktop.a11y.applications screen-keyboard-enabled true 2>/dev/null
gsettings set org.gnome.desktop.input-sources sources "[('xkb', 'dk'), ('xkb', 'us')]" 2>/dev/null
# Chromium's kiosk is a fullscreen window and sway hides the "top" layer (squeekboard's) under
# fullscreen windows: osk-overlay.so moves the keyboard to the "overlay" layer.
LD_PRELOAD=$([ -f /home/thomas/wfos/osk-overlay.so ] && echo /home/thomas/wfos/osk-overlay.so) \
  squeekboard > /tmp/squeekboard.log 2>&1 &

# WattForge OS corner, bottom-left: Home + quick controls (volume, brightness, headset, power).
python3 /home/thomas/wfos/oscorner.py > /tmp/oscorner.log 2>&1 &

# Chromium starts on the home screen, so wait (briefly) until the service answers.
for i in $(seq 1 20); do curl -s -o /dev/null http://127.0.0.1:8770/ && break; sleep 0.2; done

# Kiosk mode (no tabs or address bar): wfos.py switches between the home screen and the streaming
# site over the debug port. WebRtcPipeWireCamera off: otherwise Chromium asks the portal for the
# camera at startup and an "Allow app to Use the Camera?" dialog pops up over the kiosk.
chromium \
  --ozone-platform=wayland \
  --disable-features=WebRtcPipeWireCamera \
  --enable-wayland-ime \
  --wayland-text-input-version=3 \
  --kiosk \
  --noerrdialogs \
  --disable-session-crashed-bubble \
  --check-for-update-interval=31536000 \
  --touch-events=enabled \
  --disable-pinch \
  --overscroll-history-navigation=0 \
  --remote-debugging-port=9222 \
  http://127.0.0.1:8770/ > /tmp/chromium.log 2>&1 &

# WattForge restarts if it exits (Settings -> Quit, or a crash), as long as this sway session lives.
while [ -S "$SWAYSOCK" ] && swaymsg -t get_version >/dev/null 2>&1; do
  /home/thomas/WattForge/app/target/release/wattforge >> /tmp/wattforge.log 2>&1
  sleep 2
done
