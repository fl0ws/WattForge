#!/bin/sh
# Run on the Pi (as thomas) from the synced repo: ~/WattForge/kiosk/pi/install.sh
set -e
HERE=$(dirname "$(readlink -f "$0")")
mkdir -p ~/kiosk
# Copy, then rename: start.sh is running (a shell reads its script as it goes, and an update runs this).
for f in sway.conf session.sh start.sh; do
  cp "$HERE/$f" ~/kiosk/.$f.new && mv ~/kiosk/.$f.new ~/kiosk/$f
done
chmod +x ~/kiosk/session.sh ~/kiosk/start.sh
rm -f ~/kiosk/power.py
# WattForge OS (../os): service + home screen + corner.
mkdir -p ~/wfos
for f in "$HERE/../os/"*.py "$HERE/../os/"*.html "$HERE/../os/"*.css "$HERE/../os/"*.js; do
  cp "$f" ~/wfos/.new && mv ~/wfos/.new ~/wfos/"$(basename "$f")"
done
# On-screen keyboard above fullscreen Chromium (see osk-overlay.c; start.sh preloads it).
gcc -O2 -Wall -shared -fPIC -o ~/wfos/.osk-overlay.so "$HERE/osk-overlay.c" && mv ~/wfos/.osk-overlay.so ~/wfos/osk-overlay.so
# Corner: GTK + layer-shell from Python. Service: CDP websocket, PipeWire (sound, headsets),
# ddcutil (brightness over HDMI DDC/CI; needs i2c-dev and the i2c group), the Plex font.
PKGS="python3-gi python3-gi-cairo gir1.2-gtklayershell-0.1 python3-websocket pipewire pipewire-pulse wireplumber libspa-0.2-bluetooth ddcutil fonts-ibm-plex curl xdotool x11-xkb-utils"
dpkg -s $PKGS >/dev/null 2>&1 || sudo apt-get install -y -q $PKGS
echo i2c-dev | sudo tee /etc/modules-load.d/i2c-dev.conf >/dev/null
sudo modprobe i2c-dev
id -nG | grep -qw i2c || sudo usermod -aG i2c "$(id -un)"
sudo cp "$HERE/greetd.toml" /etc/greetd/config.toml
# Touch: the Atmel maXTouch panel is on the GPIO I2C bus (not USB), so it needs the overlay,
# and its driver sometimes fails at boot, so a oneshot service re-probes it.
CFG=/boot/firmware/config.txt
command -v dtc >/dev/null || sudo apt-get install -y -q device-tree-compiler
dtc -q -@ -I dts -O dtb -o /tmp/maxtouch.dtbo "$HERE/maxtouch-overlay.dts"
sudo install -m 644 /tmp/maxtouch.dtbo /boot/firmware/overlays/maxtouch.dtbo
grep -q '^dtparam=i2c_arm=on' $CFG || echo 'dtparam=i2c_arm=on' | sudo tee -a $CFG >/dev/null
grep -q '^dtoverlay=maxtouch' $CFG || printf '[all]\ndtoverlay=maxtouch\n' | sudo tee -a $CFG >/dev/null
sudo install -m 755 "$HERE/maxtouch-ensure.sh" /usr/local/bin/maxtouch-ensure.sh
sudo install -m 644 "$HERE/maxtouch-ensure.service" /etc/systemd/system/maxtouch-ensure.service
sudo systemctl daemon-reload
sudo systemctl enable maxtouch-ensure
sudo install -m 644 "$HERE/chromium-kiosk.flags" /etc/chromium.d/zz-wattforge-kiosk
sudo systemctl enable greetd
sudo systemctl set-default graphical.target
echo "Kiosk installed. Reboot after a first install (boot config for touch); later: sudo systemctl restart greetd."
