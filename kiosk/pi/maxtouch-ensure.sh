#!/bin/sh
# Touch for the Pi kiosk (from the kitchen panel). The atmel_mxt_ts probe intermittently fails at boot with
#   "Info Block CRC error" + "mxt_bootloader_read: i2c recv failed (-5)"
# i.e. the info-block read is corrupted that early, the driver assumes
# bootloader mode, and gives up - leaving NO input device and dead touch.
# The chip is fine a moment later, so just re-probe until it registers.
present() { grep -q "maXTouch" /proc/bus/input/devices; }
for i in 1 2 3 4 5; do
    present && { [ "$i" = 1 ] || logger -t maxtouch-ensure "recovered on attempt $i"; exit 0; }
    logger -t maxtouch-ensure "touch missing - reloading atmel_mxt_ts (attempt $i)"
    modprobe -r atmel_mxt_ts 2>/dev/null
    sleep 2
    modprobe atmel_mxt_ts
    sleep 3
done
present || logger -t maxtouch-ensure "touch STILL missing after 5 attempts"
