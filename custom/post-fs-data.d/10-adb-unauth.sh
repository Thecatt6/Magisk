#!/system/bin/sh
#
# ADB: always enabled + unauthenticated (no "Allow USB debugging?" prompt).
# Runs in post-fs-data (early, before adbd starts) so it applies to THIS boot.
#
#   ro.adb.secure=0          -> adbd never asks for RSA key authorization
#   persist.sys.usb.config   -> adb is part of the default USB function set
#
# resetprop is provided by Magisk and is on PATH for boot scripts.
# The "settings put global adb_enabled 1" part runs later in service.d.

log() { echo "[custom-adb] $*"; }

log "forcing unauthenticated ADB (post-fs-data)"

# Disable ADB authorization prompts (ro.adb.secure is normally read-only).
# Delete it first so the new value is picked up, then set it.
resetprop --delete ro.adb.secure 2>/dev/null
resetprop ro.adb.secure 0

# Make sure adb is part of the persistent USB configuration (survives reboots)
resetprop persist.sys.usb.config mtp,adb
# Also set the live (non-persistent) value for the current boot
resetprop sys.usb.config mtp,adb
resetprop sys.usb.configfs 1
