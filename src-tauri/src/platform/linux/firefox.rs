//! Firefox-family catalog discovery and Linux profile-lock detection.

use std::env;
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use linh_core::{Browser, BrowserFamily, BrowserProfile, InstallKind, ProfileKind, Target};

use super::dirs::Dirs;
use crate::platform::logging::log_line;

/// Return profiles from the catalog belonging to this desktop entry's install.
pub fn profiles_for(browser: &Browser, dirs: &Dirs) -> Vec<BrowserProfile> {
    let config_home = if dirs.in_flatpak {
        // Linh's own XDG_CONFIG_HOME belongs to its sandbox, not the host browser.
        dirs.home.join(".config")
    } else {
        dirs.config_home.clone()
    };
    let force_legacy = !dirs.in_flatpak && env::var("MOZ_LEGACY_HOME").as_deref() == Ok("1");
    for root in catalog_roots(browser, &dirs.home, &config_home, force_legacy) {
        if !root.join("profiles.ini").is_file() {
            continue;
        }
        // Wrappers do not reliably identify Firefox's install directory for
        // CityHash64. A sole Install row is unambiguous; multiple rows fall
        // back to profiles.ini's Default=1 instead of guessing a hash.
        let install_hash = sole_install_hash(&root);
        match linh_core::read_firefox_catalog(&root, install_hash.as_deref()) {
            Ok(catalog) => {
                for warning in catalog.warnings {
                    log_line(
                        dirs,
                        &format!(
                            "Firefox catalog {} group {}: {}",
                            root.display(),
                            warning.store_id,
                            warning.reason
                        ),
                    );
                }
                return catalog.profiles;
            }
            Err(error) => log_line(
                dirs,
                &format!("Firefox catalog {}: {error}", root.display()),
            ),
        }
    }
    Vec::new()
}

/// Firefox's GetLegacyOrXDGHomePath chooses the legacy app-data directory
/// when LegacyHomeExists or MOZ_LEGACY_HOME=1; only then does it consult
/// XDG_CONFIG_HOME. LibreWolf's current build additionally requires a
/// profiles.ini in its legacy root. Source:
/// https://searchfox.org/firefox-main/source/toolkit/xre/nsXREDirProvider.cpp#3590-3623
/// https://librewolf.net/docs/faq/#how-do-i-migrate-to-the-new-xdg-paths
fn legacy_or_xdg(
    legacy: PathBuf,
    xdg: PathBuf,
    force_legacy: bool,
    requires_catalog: bool,
) -> Vec<PathBuf> {
    let has_legacy = if requires_catalog {
        legacy.join("profiles.ini").is_file()
    } else {
        legacy.is_dir()
    };
    vec![if has_legacy || force_legacy {
        legacy
    } else {
        xdg
    }]
}

fn catalog_roots(
    browser: &Browser,
    home: &Path,
    config_home: &Path,
    force_legacy: bool,
) -> Vec<PathBuf> {
    match &browser.install {
        InstallKind::Flatpak { app_id } => match app_id.as_str() {
            "org.mozilla.firefox" => legacy_or_xdg(
                home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
                home.join(".var/app/org.mozilla.firefox/config/mozilla/firefox"),
                false,
                false,
            ),
            "io.gitlab.librewolf-community" => legacy_or_xdg(
                home.join(".var/app/io.gitlab.librewolf-community/.librewolf"),
                home.join(".var/app/io.gitlab.librewolf-community/config/librewolf/librewolf"),
                false,
                true,
            ),
            "app.zen_browser.zen" => {
                let app_home = home.join(".var/app/app.zen_browser.zen");
                let legacy = if app_home.join(".zen").is_dir() {
                    app_home.join(".zen")
                } else {
                    app_home.join("zen")
                };
                legacy_or_xdg(legacy, app_home.join("config/zen"), false, false)
            }
            _ => Vec::new(),
        },
        InstallKind::Native { exec } => {
            let identity = format!(
                "{} {}",
                browser.id.to_ascii_lowercase(),
                exec.to_ascii_lowercase()
            );
            if identity.contains("librewolf") {
                legacy_or_xdg(
                    home.join(".librewolf"),
                    config_home.join("librewolf/librewolf"),
                    force_legacy,
                    true,
                )
            } else if identity.contains("zen") {
                legacy_or_xdg(
                    home.join(".zen"),
                    config_home.join("zen"),
                    force_legacy,
                    false,
                )
            } else if identity.contains("firefox") {
                if identity.contains("/snap/bin/firefox")
                    || identity.contains("snap run firefox")
                    || browser.id.starts_with("firefox_firefox")
                {
                    vec![home.join("snap/firefox/common/.mozilla/firefox")]
                } else {
                    legacy_or_xdg(
                        home.join(".mozilla/firefox"),
                        config_home.join("mozilla/firefox"),
                        force_legacy,
                        false,
                    )
                }
            } else {
                Vec::new()
            }
        }
    }
}

fn sole_install_hash(root: &Path) -> Option<String> {
    let mut hashes = std::collections::HashSet::new();
    for file in ["installs.ini", "profiles.ini"] {
        if let Ok(contents) = fs::read_to_string(root.join(file)) {
            for line in contents.lines() {
                if let Some(hash) = line
                    .trim()
                    .strip_prefix("[Install")
                    .and_then(|section| section.strip_suffix(']'))
                {
                    if !hash.is_empty() && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        hashes.insert(hash.to_owned());
                    }
                }
            }
        }
    }
    if hashes.len() == 1 {
        hashes.into_iter().next()
    } else {
        None
    }
}

/// Detect a running profile from its lock without trusting host PIDs in Flatpak.
pub fn target_profile_running(browser: &Browser, target: &Target) -> bool {
    if browser.family != BrowserFamily::Firefox {
        return false;
    }
    let Some(id) = target.profile.as_deref() else {
        return false;
    };
    let Ok(ProfileKind::FirefoxPath(path)) = ProfileKind::from_id(id) else {
        return false;
    };
    profile_running(&path, super::flatpak::is_flatpak())
}

fn profile_running(path: &Path, in_flatpak: bool) -> bool {
    if !in_flatpak {
        // Keep the native PID check: outside Linh's PID namespace, it can
        // distinguish a live Firefox symlink from one left after a crash.
        if let Ok(link) = fs::read_link(path.join("lock")) {
            let link = link.to_string_lossy();
            // Firefox's Linux symlink target is <ip>:+<pid>. The IP can change
            // across network namespaces, while the PID is enough to reject a
            // stale lock; leave the address uninterpreted.
            if let Some((_, pid)) = link.rsplit_once(":+") {
                if let Ok(pid) = pid.parse::<u32>() {
                    return pid > 0 && Path::new("/proc").join(pid.to_string()).exists();
                }
            }
        }
        return parentlock_held(path).unwrap_or(false);
    }

    // Flatpak unshares the PID namespace, so the host PID in Firefox's
    // symlink cannot be checked against this process's /proc. F_GETLK asks
    // the kernel about the same inode even when the profile is bind-mounted.
    // If that probe is unavailable, a symlink is safer to treat as live.
    parentlock_held(path).unwrap_or_else(|| fs::symlink_metadata(path.join("lock")).is_ok())
}

fn parentlock_held(path: &Path) -> Option<bool> {
    // Firefox also locks .parentlock using fcntl. Mere file existence is
    // insufficient: the file remains after a crash.
    let Ok(file) = File::open(path.join(".parentlock")) else {
        return None;
    };
    let mut lock = libc::flock {
        l_type: libc::F_WRLCK as i16,
        l_whence: libc::SEEK_SET as i16,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
    (result == 0).then_some(lock.l_type != libc::F_UNLCK as i16)
}

#[cfg(test)]
mod tests {
    use super::super::flatpak;
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("linh-firefox-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn browser(id: &str, install: InstallKind) -> Browser {
        Browser {
            id: id.into(),
            display_name: id.into(),
            family: BrowserFamily::Firefox,
            install,
            profiles: Vec::new(),
            supports_private: true,
            icon: None,
            desktop_file: None,
        }
    }

    #[test]
    fn maps_each_install_to_its_own_catalog() {
        let home = Path::new("/fixture-home");
        let cases = [
            (
                browser(
                    "firefox",
                    InstallKind::Native {
                        exec: "/usr/bin/firefox %U".into(),
                    },
                ),
                ".config/mozilla/firefox",
            ),
            (
                browser(
                    "firefox-developer-edition",
                    InstallKind::Native {
                        exec: "/opt/firefox-developer-edition/firefox %U".into(),
                    },
                ),
                ".config/mozilla/firefox",
            ),
            (
                browser(
                    "firefox-nightly",
                    InstallKind::Native {
                        exec: "/opt/firefox/firefox %U".into(),
                    },
                ),
                ".config/mozilla/firefox",
            ),
            (
                browser(
                    "firefox-esr",
                    InstallKind::Native {
                        exec: "/usr/bin/firefox-esr %U".into(),
                    },
                ),
                ".config/mozilla/firefox",
            ),
            (
                browser(
                    "firefox_firefox",
                    InstallKind::Native {
                        exec: "/snap/bin/firefox %U".into(),
                    },
                ),
                "snap/firefox/common/.mozilla/firefox",
            ),
            (
                browser(
                    "firefox",
                    InstallKind::Flatpak {
                        app_id: "org.mozilla.firefox".into(),
                    },
                ),
                ".var/app/org.mozilla.firefox/config/mozilla/firefox",
            ),
            (
                browser(
                    "librewolf",
                    InstallKind::Native {
                        exec: "/usr/bin/librewolf %U".into(),
                    },
                ),
                ".config/librewolf/librewolf",
            ),
            (
                browser(
                    "librewolf",
                    InstallKind::Flatpak {
                        app_id: "io.gitlab.librewolf-community".into(),
                    },
                ),
                ".var/app/io.gitlab.librewolf-community/config/librewolf/librewolf",
            ),
            (
                browser(
                    "zen",
                    InstallKind::Native {
                        exec: "/opt/zen/zen %U".into(),
                    },
                ),
                ".config/zen",
            ),
            (
                browser(
                    "zen",
                    InstallKind::Flatpak {
                        app_id: "app.zen_browser.zen".into(),
                    },
                ),
                ".var/app/app.zen_browser.zen/config/zen",
            ),
        ];
        for (browser, expected) in cases {
            assert_eq!(
                catalog_roots(&browser, home, &home.join(".config"), false)[0],
                home.join(expected)
            );
        }
    }

    #[test]
    fn legacy_catalog_wins_when_both_roots_exist() {
        // Firefox's GetLegacyOrXDGHomePath checks LegacyHomeExists before
        // XDG_CONFIG_HOME. LibreWolf's FAQ and Zen's compatibility note
        // confirm the same precedence for initialized legacy catalogs.
        // https://searchfox.org/firefox-main/source/toolkit/xre/nsXREDirProvider.cpp#3590-3623
        // https://librewolf.net/docs/faq/#how-do-i-migrate-to-the-new-xdg-paths
        // https://github.com/zen-browser/desktop/discussions/12366
        for (id, legacy, xdg) in [
            ("firefox", ".mozilla/firefox", ".config/mozilla/firefox"),
            ("librewolf", ".librewolf", ".config/librewolf/librewolf"),
            ("zen", ".zen", ".config/zen"),
        ] {
            let temp = temp_root(id);
            let home = temp.as_path();
            let browser = browser(
                id,
                InstallKind::Native {
                    exec: format!("/usr/bin/{id} %U"),
                },
            );
            let dirs = Dirs {
                home: home.into(),
                config_home: home.join(".config"),
                state_home: home.join("state"),
                application_dirs: Vec::new(),
                in_flatpak: false,
            };
            for (root, name) in [(legacy, "Legacy"), (xdg, "XDG")] {
                let root = home.join(root);
                fs::create_dir_all(root.join("Profiles/p")).unwrap();
                fs::write(
                    root.join("profiles.ini"),
                    format!("[Profile0]\nName={name}\nIsRelative=1\nPath=Profiles/p\nDefault=1\n"),
                )
                .unwrap();
            }
            assert_eq!(
                profiles_for(&browser, &dirs)[0].display_name,
                "Legacy",
                "{id}"
            );
            fs::remove_dir_all(home.join(legacy)).unwrap();
            assert_eq!(profiles_for(&browser, &dirs)[0].display_name, "XDG", "{id}");
            fs::create_dir_all(home.join(legacy)).unwrap();
            if id == "librewolf" {
                // The packaged LibreWolf skips an empty legacy directory.
                assert_eq!(profiles_for(&browser, &dirs)[0].display_name, "XDG");
            } else {
                assert!(
                    profiles_for(&browser, &dirs).is_empty(),
                    "{id} uses the empty legacy root"
                );
            }
            fs::remove_dir_all(temp).unwrap();
        }
    }

    #[test]
    fn custom_xdg_root_and_forced_legacy_follow_gecko_rules() {
        let temp = temp_root("custom-xdg");
        let browser = browser(
            "firefox",
            InstallKind::Native {
                exec: "firefox %U".into(),
            },
        );
        let custom = temp.join("custom-config");
        assert_eq!(
            catalog_roots(&browser, &temp, &custom, false),
            vec![custom.join("mozilla/firefox")]
        );
        assert_eq!(
            catalog_roots(&browser, &temp, &custom, true),
            vec![temp.join(".mozilla/firefox")]
        );
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn install_default_is_selected_only_when_hash_is_unambiguous() {
        let root = temp_root("install-hash");
        fs::write(
            root.join("installs.ini"),
            "[InstallABC123]\nDefault=Profiles/work\n",
        )
        .unwrap();
        assert_eq!(sole_install_hash(&root).as_deref(), Some("ABC123"));
        fs::write(
            root.join("profiles.ini"),
            "[InstallDEF456]\nDefault=Profiles/other\n",
        )
        .unwrap();
        assert_eq!(sole_install_hash(&root), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn live_symlink_and_stale_symlink_are_distinguished() {
        let temp = temp_root("lock");
        let lock = temp.join("lock");
        std::os::unix::fs::symlink(format!("127.0.0.1:+{}", std::process::id()), &lock).unwrap();
        assert!(profile_running(&temp, false));
        fs::remove_file(&lock).unwrap();
        std::os::unix::fs::symlink("127.0.0.1:+2147483647", &lock).unwrap();
        assert!(!profile_running(&temp, false));
        // The host PID is invisible in Linh's Flatpak PID namespace. When
        // .parentlock cannot be probed, retain the symlink as evidence.
        assert!(profile_running(&temp, true));
        fs::write(temp.join(".parentlock"), "").unwrap();
        assert!(!profile_running(&temp, false));
        assert!(!profile_running(&temp, true));
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn parentlock_is_live_only_while_another_process_holds_fcntl_lock() {
        let temp = temp_root("parentlock");
        let path = temp.join(".parentlock");
        fs::write(&path, "").unwrap();
        assert!(!profile_running(&temp, false));
        assert!(!profile_running(&temp, true));
        let file = File::options().read(true).write(true).open(&path).unwrap();
        let fd = file.as_raw_fd();
        let mut pipe = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe.as_mut_ptr()) }, 0);
        let child = unsafe { libc::fork() };
        assert!(child >= 0);
        if child == 0 {
            unsafe {
                libc::close(pipe[0]);
                let mut lock = libc::flock {
                    l_type: libc::F_WRLCK as i16,
                    l_whence: libc::SEEK_SET as i16,
                    l_start: 0,
                    l_len: 0,
                    l_pid: 0,
                };
                let ready: u8 = u8::from(libc::fcntl(fd, libc::F_SETLK, &mut lock) == 0);
                libc::write(pipe[1], (&ready as *const u8).cast(), 1);
                libc::pause();
                libc::_exit(0);
            }
        }
        unsafe {
            libc::close(pipe[1]);
        }
        let mut ready = 0_u8;
        let received = unsafe { libc::read(pipe[0], (&mut ready as *mut u8).cast(), 1) };
        let live_native = profile_running(&temp, false);
        let live_sandbox = profile_running(&temp, true);
        unsafe {
            libc::kill(child, libc::SIGTERM);
            libc::waitpid(child, std::ptr::null_mut(), 0);
            libc::close(pipe[0]);
        }
        assert_eq!(received, 1);
        assert_eq!(ready, 1);
        assert!(live_native);
        assert!(live_sandbox);
        assert!(!profile_running(&temp, false));
        assert!(!profile_running(&temp, true));
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn sandbox_uses_host_home_catalog_and_preserves_host_profile_path() {
        let temp = temp_root("sandbox");
        let home = temp.as_path();
        let root = home.join(".var/app/org.mozilla.firefox/.mozilla/firefox");
        fs::create_dir_all(root.join("Profiles/work")).unwrap();
        fs::write(
            root.join("profiles.ini"),
            "[Profile0]\nName=Work\nIsRelative=1\nPath=Profiles/work\nDefault=1\n",
        )
        .unwrap();
        let dirs = Dirs {
            home: home.into(),
            config_home: home.join(".var/app/dev.hieutk.linh/config"),
            state_home: home.join("state"),
            application_dirs: Vec::new(),
            in_flatpak: true,
        };
        let browser = browser(
            "org.mozilla.firefox",
            InstallKind::Flatpak {
                app_id: "org.mozilla.firefox".into(),
            },
        );
        let profiles = profiles_for(&browser, &dirs);
        assert_eq!(profiles.len(), 1);
        assert_eq!(
            profiles[0].id,
            format!("firefox-path:{}", root.join("Profiles/work").display())
        );
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn launch_argv_for_native_snap_and_flatpak_running_and_private() {
        let path = PathBuf::from("/fixture-home/.mozilla/firefox/Profiles/work");
        let id = ProfileKind::FirefoxPath(path.clone()).id().unwrap();
        let cases = [
            (
                browser(
                    "firefox",
                    InstallKind::Native {
                        exec: "/usr/bin/firefox %U".into(),
                    },
                ),
                "/usr/bin/firefox",
                vec![],
            ),
            (
                browser(
                    "firefox_firefox",
                    InstallKind::Native {
                        exec: "/snap/bin/firefox %U".into(),
                    },
                ),
                "/snap/bin/firefox",
                vec![],
            ),
            (
                browser(
                    "org.mozilla.firefox",
                    InstallKind::Flatpak {
                        app_id: "org.mozilla.firefox".into(),
                    },
                ),
                "flatpak",
                vec!["run", "org.mozilla.firefox"],
            ),
        ];
        for (browser, program, prefix) in cases {
            for running in [false, true] {
                for private in [false, true] {
                    let target = Target {
                        browser: browser.id.clone(),
                        profile: Some(id.clone()),
                        private,
                    };
                    let cmd = linh_core::build_launch_command_with_profile_running(
                        &browser,
                        &target,
                        "https://example.com",
                        running,
                    )
                    .unwrap();
                    assert_eq!(cmd.program, program);
                    let mut expected: Vec<String> = prefix.iter().map(|s| s.to_string()).collect();
                    expected.extend(["--profile".into(), path.to_string_lossy().into_owned()]);
                    if !running {
                        expected.push("--new-instance".into());
                    }
                    expected.push(if private { "--private-window" } else { "-url" }.into());
                    expected.push("https://example.com".into());
                    assert_eq!(cmd.args, expected);
                    let wrapped = flatpak::wrap_for_sandbox(cmd, true);
                    assert_eq!(wrapped.program, "flatpak-spawn");
                    assert_eq!(wrapped.args[0], "--host");
                    assert_eq!(wrapped.args[1], program);
                    assert_eq!(&wrapped.args[2..], expected);
                }
            }
        }
    }
}
