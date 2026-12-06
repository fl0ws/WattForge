#!/bin/sh
# greetd runs this as thomas on tty7: the kiosk session.
exec sway -c /home/thomas/kiosk/sway.conf > /tmp/sway.log 2>&1
