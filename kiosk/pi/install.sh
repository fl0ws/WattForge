#!/bin/sh
# Run on the Pi (as thomas) from the synced repo: ~/WattForge/kiosk/pi/install.sh
set -e
HERE=$(dirname "$(readlink -f "$0")")
mkdir -p ~/kiosk
cp "$HERE/sway.conf" "$HERE/session.sh" "$HERE/start.sh" "$HERE/power.py" ~/kiosk/
chmod +x ~/kiosk/session.sh ~/kiosk/start.sh
# Power button (power.py): GTK + layer-shell from Python.
dpkg -s gir1.2-gtklayershell-0.1 python3-gi-cairo >/dev/null 2>&1 || sudo apt-get install -y -q python3-gi python3-gi-cairo gir1.2-gtklayershell-0.1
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
