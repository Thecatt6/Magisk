#!/system/bin/sh
#######################################################################################
# Persistent Customization - Deploy Script
#######################################################################################
#
# This script is embedded into the boot image ramdisk by the Magisk patcher and
# executed by magiskd at every post-fs-data boot stage, running as root in the
# unrestricted "magisk" SELinux domain with the Magisk tmpfs and busybox on PATH.
#
# Because it lives in the ramdisk (boot/vendor_boot partition), it survives a
# factory reset: /data is wiped, but this script is not, so everything it creates
# is automatically re-provisioned on the next boot.
#
# The whole custom/ folder is available at runtime in:
#
#     $CUSTOMDIR   (same folder as this script, in the Magisk tmpfs)
#
# The script is only executed when /data/adb/.custom_version differs from the
# shipped VERSION file (or after a factory reset, when the marker is missing).
# Keep the actions below idempotent.
#
#######################################################################################

# Paths (defaults match a real device; overridable via environment for testing)
MODULEROOT=${MODULEROOT:-/data/adb/modules}
SECURE_DIR=${SECURE_DIR:-/data/adb}

# Path to the magisk binary (used to install module zips the official way)
MAGISK_BIN="$MAGISKTMP/magisk"
[ -x "$MAGISK_BIN" ] || MAGISK_BIN="magisk"

ui_print() { echo "[custom] $1"; }

#######################################################################################
# EXAMPLE 1: Install module ZIPs bundled in the ramdisk (the OFFICIAL way)
#
# Put flashable Magisk module zips under:  custom/modules-zk/*.zip
# They are installed with `magisk --install-module`, which runs each module's
# own customize.sh (checks, patches, permissions) exactly like a manual flash.
#
# NOTE: Magisk stages freshly installed modules on the NEXT boot, so after a
# factory reset the module becomes active on the second boot (one automatic
# reboot). This is inherent to Magisk's module-update mechanism.
#######################################################################################
install_module_zips() {
  [ -d "$CUSTOMDIR/modules-zk" ] || return 0
  for zip in "$CUSTOMDIR"/modules-zk/*.zip; do
    [ -f "$zip" ] || continue
    name=$(basename "$zip")
    # Skip if already installed (check by module id read from the zip)
    ui_print "- Installing module zip: $name"
    "$MAGISK_BIN" --install-module "$zip" >/dev/null 2>&1
    rc=$?
    if [ $rc -eq 0 ]; then
      ui_print "  -> staged for next boot"
    else
      ui_print "  ! install failed (rc=$rc) - module may not be compatible with this device"
    fi
  done
}

#######################################################################################
# EXAMPLE 2: (Re)drop boot scripts that survive factory reset
#
# Files placed in custom/post-fs-data.d/ and custom/service.d/ are refreshed into
# /data/adb/post-fs-data.d/ and /data/adb/service.d/ on every deploy. They then
# run at every boot like ordinary Magisk scripts.
#######################################################################################
install_boot_scripts() {
  for stage in post-fs-data service; do
    src="$CUSTOMDIR/$stage.d"
    dst="$SECURE_DIR/$stage.d"
    [ -d "$src" ] || continue
    mkdir -p "$dst"
    for f in "$src"/*; do
      [ -f "$f" ] || continue
      case "$(basename "$f")" in .*) continue ;; esac  # skip dotfiles/placeholders
      ui_print "- Installing $stage script: $(basename "$f")"
      cp -af "$f" "$dst/"
      chmod 0755 "$dst/$(basename "$f")"
    done
  done
}

#######################################################################################
# EXAMPLE 3: (Re)install module FOLDERS bundled in the ramdisk
#
# Put complete Magisk module folders under:  custom/modules/<module_id>/
# (each with module.prop). They are copied straight into /data/adb/modules and
# are mounted during the SAME boot. Use this for simple "system overlay"
# modules; prefer modules-zk (EXAMPLE 1) when the module ships a customize.sh
# that must run.
#######################################################################################
install_bundled_modules() {
  [ -d "$CUSTOMDIR/modules" ] || return 0
  for mod in "$CUSTOMDIR"/modules/*; do
    [ -d "$mod" ] || continue
    name=$(basename "$mod")
    case "$name" in .*) continue ;; esac
    ui_print "- Installing bundled module folder: $name"
    rm -rf "$MODULEROOT/$name"
    mkdir -p "$MODULEROOT/$name"
    cp -af "$mod/." "$MODULEROOT/$name/"
    rm -f "$MODULEROOT/$name/skip_mount"
    restorecon -RF "$MODULEROOT/$name" 2>/dev/null
  done
}

#######################################################################################
# <<<< PUT YOUR EXTRA CUSTOMIZATIONS BELOW >>>>
#
# Examples:
#   resetprop --delete ro.product.model
#   resetprop ro.something value
#   settings put global ...        (only works later, in service.d / late_start)
#
#######################################################################################

install_module_zips
install_boot_scripts
install_bundled_modules
