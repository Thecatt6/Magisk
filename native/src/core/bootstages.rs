use crate::consts::{APP_PACKAGE_NAME, BBPATH, DATABIN, MODULEROOT, SECURE_DIR};
use crate::daemon::MagiskD;
use crate::ffi::{
    DbEntryKey, RequestCode, check_key_combo, exec_common_scripts, exec_module_scripts,
    exec_script, get_magisk_tmp, initialize_denylist,
};
use crate::logging::setup_logfile;
use crate::module::disable_modules;
use crate::mount::{clean_mounts, setup_preinit_dir};
use crate::resetprop::{get_prop, set_prop};
use crate::selinux::restorecon;
use base::const_format::concatcp;
use base::{BufReadExt, FsPathBuilder, ResultExt, cstr, error, info};
use bitflags::bitflags;
use nix::fcntl::OFlag;
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

bitflags! {
    #[derive(Default)]
    pub struct BootState : u32 {
        const PostFsDataDone = 1 << 0;
        const LateStartDone = 1 << 1;
        const BootComplete = 1 << 2;
        const SafeMode = 1 << 3;
    }
}

impl MagiskD {
    fn setup_magisk_env(&self) -> bool {
        info!("* Initializing Magisk environment");

        let mut buf = cstr::buf::default();

        let app_bin_dir = buf
            .append_path(self.app_data_dir())
            .append_path("0")
            .append_path(APP_PACKAGE_NAME)
            .append_path("install");

        // Alternative binaries paths
        let alt_bin_dirs = &[
            cstr!("/cache/data_adb/magisk"),
            cstr!("/data/magisk"),
            app_bin_dir,
        ];
        for dir in alt_bin_dirs {
            if dir.exists() {
                cstr!(DATABIN).remove_all().ok();
                dir.copy_to(cstr!(DATABIN)).ok();
                dir.remove_all().ok();
            }
        }
        cstr!("/cache/data_adb").remove_all().ok();

        // Directories in /data/adb
        cstr!(SECURE_DIR).follow_link().chmod(0o700).log_ok();
        cstr!(DATABIN).mkdir(0o755).log_ok();
        cstr!(MODULEROOT).mkdir(0o755).log_ok();
        cstr!(concatcp!(SECURE_DIR, "/post-fs-data.d"))
            .mkdir(0o755)
            .log_ok();
        cstr!(concatcp!(SECURE_DIR, "/service.d"))
            .mkdir(0o755)
            .log_ok();
        restorecon();

        let busybox = cstr!(concatcp!(DATABIN, "/busybox"));
        if !busybox.exists() {
            return false;
        }

        let tmp_bb = buf.append_path(get_magisk_tmp()).append_path(BBPATH);
        tmp_bb.mkdirs(0o755).ok();
        tmp_bb.append_path("busybox");
        busybox.copy_to(tmp_bb).ok();
        tmp_bb.follow_link().chmod(0o755).log_ok();

        // Install busybox applets
        Command::new(&tmp_bb)
            .arg("--install")
            .arg("-s")
            .arg(tmp_bb.parent_dir().unwrap_or_default())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .log_ok();

        // magisk32 and magiskpolicy are not installed into ramdisk and has to be copied
        // from data to magisk tmp
        let magisk32 = cstr!(concatcp!(DATABIN, "/magisk32"));
        if magisk32.exists() {
            let tmp = buf.append_path(get_magisk_tmp()).append_path("magisk32");
            magisk32.copy_to(tmp).log_ok();
        }
        let magiskpolicy = cstr!(concatcp!(DATABIN, "/magiskpolicy"));
        if magiskpolicy.exists() {
            let tmp = buf
                .append_path(get_magisk_tmp())
                .append_path("magiskpolicy");
            magiskpolicy.copy_to(tmp).log_ok();
        }

        true
    }

    /// Deploy the custom payload baked into the ramdisk.
    ///
    /// The `custom/` folder lives in the Magisk tmpfs (extracted by magiskinit from
    /// the boot ramdisk), so it is never wiped by a factory reset. When the shipped
    /// `custom/VERSION` differs from the marker stored in `/data/adb` (or the marker
    /// is missing, e.g. after a factory reset), run `custom/deploy.sh` which
    /// re-provisions the user's customizations into `/data`.
    fn deploy_custom_payload(&self) {
        let magisk_tmp = get_magisk_tmp();

        let mut custom_dir = cstr::buf::default();
        custom_dir.append_path(magisk_tmp).append_path("custom");

        let mut deploy_sh = cstr::buf::default();
        deploy_sh
            .append_path(magisk_tmp)
            .append_path("custom")
            .append_path("deploy.sh");
        if !deploy_sh.exists() {
            return;
        }

        let mut version_file = cstr::buf::default();
        version_file
            .append_path(magisk_tmp)
            .append_path("custom")
            .append_path("VERSION");
        let version = std::fs::read_to_string(&version_file)
            .unwrap_or_default()
            .trim()
            .to_string();

        let marker = cstr!(concatcp!(SECURE_DIR, "/.custom_version"));
        let installed = std::fs::read_to_string(marker)
            .unwrap_or_default()
            .trim()
            .to_string();

        if version == installed && marker.exists() {
            return;
        }

        info!("* Deploying custom payload (version: {})", version);
        // Expose the payload directory and Magisk tmpfs to the deploy script.
        // env mutation is unsafe in Rust 2024; this runs single-threaded at boot.
        unsafe {
            std::env::set_var(cstr!("MAGISKTMP"), magisk_tmp);
            std::env::set_var(cstr!("CUSTOMDIR"), &custom_dir);
        }
        exec_script(&deploy_sh);
        unsafe { std::env::remove_var(cstr!("CUSTOMDIR")) };

        // Record the deployed version so the script only re-runs on changes/reset
        use std::io::Write;
        if let Ok(mut file) =
            marker.create(OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_TRUNC, 0o600)
        {
            file.write_all(version.as_bytes()).log_ok();
        }
    }

    fn post_fs_data(&self) -> bool {
        setup_logfile();
        info!("** post-fs-data mode running");

        self.preserve_stub_apk();

        // Force ADB on and unauthenticated as early as possible. This must run
        // before the Magisk environment checks below: on the first boot after a
        // factory reset /data/adb/magisk (busybox + boot scripts) is not
        // provisioned yet, so the shell-based resetprop scripts never run. Setting
        // the properties here (via the built-in resetprop, no external tools)
        // guarantees ADB works even on that first boot.
        force_adb_unauthenticated();

        // Check secure dir
        let secure_dir = cstr!(SECURE_DIR);
        if !secure_dir.exists() {
            if self.sdk_int < 24 {
                secure_dir.mkdir(0o700).log_ok();
            } else {
                error!("* {} is not present, abort", SECURE_DIR);
                return true;
            }
        }

        self.prune_su_access();

        if !self.setup_magisk_env() {
            error!("* Magisk environment incomplete, abort");
            return true;
        }

        // Check safe mode
        let boot_cnt = self.get_db_setting(DbEntryKey::BootloopCount);
        self.set_db_setting(DbEntryKey::BootloopCount, boot_cnt + 1)
            .log()
            .ok();
        let safe_mode = boot_cnt >= 2
            || get_prop(cstr!("persist.sys.safemode")) == "1"
            || get_prop(cstr!("ro.sys.safemode")) == "1"
            || check_key_combo();

        if safe_mode {
            info!("* Safe mode triggered");
            // Disable all modules and zygisk so next boot will be clean
            disable_modules();
            self.set_db_setting(DbEntryKey::ZygiskConfig, 0).log_ok();
            return true;
        }

        // Re-provision customizations baked into the ramdisk (survives factory reset).
        // Runs before module handling so modules installed by deploy.sh mount this boot.
        self.deploy_custom_payload();

        exec_common_scripts(cstr!("post-fs-data"));
        self.zygisk_enabled.store(
            self.get_db_setting(DbEntryKey::ZygiskConfig) != 0,
            Ordering::Release,
        );
        initialize_denylist();
        self.handle_modules();
        clean_mounts();

        false
    }

    fn late_start(&self) {
        setup_logfile();
        info!("** late_start service mode running");

        exec_common_scripts(cstr!("service"));
        if let Some(module_list) = self.module_list.get() {
            exec_module_scripts(cstr!("service"), module_list);
        }
    }

    fn boot_complete(&self) {
        setup_logfile();
        info!("** boot-complete triggered");

        // Reset the bootloop counter once we have boot-complete
        self.set_db_setting(DbEntryKey::BootloopCount, 0).log_ok();

        // At this point it's safe to create the folder
        let secure_dir = cstr!(SECURE_DIR);
        if !secure_dir.exists() {
            secure_dir.mkdir(0o700).log_ok();
        }

        setup_preinit_dir();
        self.ensure_manager();
        if self.zygisk_enabled.load(Ordering::Relaxed) {
            self.zygisk.lock().reset(true);
        }
    }

    pub fn boot_stage_handler(&self, client: UnixStream, code: RequestCode) {
        // Make sure boot stage execution is always serialized
        let mut state = self.boot_stage_lock.lock();

        match code {
            RequestCode::POST_FS_DATA
                if check_data() && !state.contains(BootState::PostFsDataDone) =>
            {
                if self.post_fs_data() {
                    state.insert(BootState::SafeMode);
                }
                state.insert(BootState::PostFsDataDone);
            }
            RequestCode::LATE_START => {
                drop(client);
                if state.contains(BootState::PostFsDataDone) && !state.contains(BootState::SafeMode)
                {
                    self.late_start();
                    state.insert(BootState::LateStartDone);
                }
            }
            RequestCode::BOOT_COMPLETE => {
                drop(client);
                if state.contains(BootState::PostFsDataDone) {
                    state.insert(BootState::BootComplete);
                    self.boot_complete()
                }
            }
            _ => {}
        }
    }
}

/// Force ADB enabled and unauthenticated on every boot.
///
/// `ro.adb.secure=0` removes the RSA "Allow USB debugging?" authorization
/// prompt; adding `adb` to the USB function sets (sys/persist sys.usb.config)
/// makes adbd start as a default USB function. Done entirely with the built-in
/// resetprop so it does not depend on busybox or /data being provisioned, which
/// matters on the first boot after a factory reset.
fn force_adb_unauthenticated() {
    info!("* Forcing unauthenticated ADB (always on)");
    set_prop(cstr!("ro.adb.secure"), cstr!("0"));
    set_prop(cstr!("sys.usb.config"), cstr!("mtp,adb"));
    set_prop(cstr!("persist.sys.usb.config"), cstr!("mtp,adb"));
    set_prop(cstr!("sys.usb.configfs"), cstr!("1"));
}

fn check_data() -> bool {
    if let Ok(file) = cstr!("/proc/mounts").open(OFlag::O_RDONLY | OFlag::O_CLOEXEC) {
        let mut mnt = false;
        BufReader::new(file).for_each_line(|line| {
            if line.contains(" /data ") && !line.contains("tmpfs") {
                mnt = true;
                return false;
            }
            true
        });
        if !mnt {
            return false;
        }
        let crypto = get_prop(cstr!("ro.crypto.state"));
        return if !crypto.is_empty() {
            if crypto != "encrypted" {
                // Unencrypted, we can directly access data
                true
            } else {
                // Encrypted, check whether vold is started
                !get_prop(cstr!("init.svc.vold")).is_empty()
            }
        } else {
            // ro.crypto.state is not set, assume it's unencrypted
            true
        };
    }
    false
}
