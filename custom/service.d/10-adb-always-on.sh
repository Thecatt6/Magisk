#!/system/bin/sh
#
# ADB: enable the developer setting and keep it on.
# Runs in service.d (late, /data is up). Waits for the system to settle, then
# forces ADB on through the settings provider and makes it the default USB
# function. Works whether or not the UI option was ever enabled.
#
# The security/authorization side (ro.adb.secure=0) is handled in post-fs-data.

log() { echo "[custom-adb] $*"; }

# 'settings' only works once the system server is up. Wait briefly.
i=0
while [ "$i" -lt 60 ]; do
  if settings get global adb_enabled >/dev/null 2>&1; then
    break
  fi
  sleep 2
  i=$((i + 1))
done

log "enabling ADB in system settings (service)"

# Enable the "USB debugging" global switch (0/1)
settings put global adb_enabled 1 2>/dev/null

# Keep ADB as a default USB function and allow it even without authorization
settings put global package_verifier_enable 0 2>/dev/null

# Re-apply USB function set and make adbd read the (now forced) config
resetprop persist.sys.usb.config mtp,adb 2>/dev/null
setprop sys.usb.config mtp,adb 2>/dev/null

# Restart adbd so it picks up ro.adb.secure=0 / the new config
setprop ctl.restart adbd 2>/dev/null

log "ADB always-on applied"
