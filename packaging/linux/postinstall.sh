#!/bin/sh
# Containers and chroots may not have a running udev daemon.
if [ -S /run/udev/control ] && udevadm control --reload-rules; then
    udevadm trigger --action=change --subsystem-match=hidraw || true
fi
exit 0
