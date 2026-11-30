//! Firefox-family catalog discovery and Linux profile-lock detection.

use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use linh_core::{Browser, BrowserFamily, BrowserProfile, InstallKind, ProfileKind, Target};

use super::dirs::Dirs;
use crate::platform::logging::log_line;

/// Return profiles from the catalog belonging to this desktop entry's install.
pub fn profiles_for(browser: &Browser, dirs: &Dirs) -> Vec<BrowserProfile> {
    for root in catalog_roots(browser, &dirs.home) {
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

/// Candidate roots in priority order. XDG wins over legacy when both have
/// catalogs; each browser install is kept separate from other install kinds.
fn catalog_roots(browser: &Browser, home: &Path) -> Vec<PathBuf> {
    match &browser.install {
        InstallKind::Flatpak { app_id } => match app_id.as_str() {
            "org.mozilla.firefox" => vec![
                home.join(".var/app/org.mozilla.firefox/config/mozilla/firefox"),
                home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
            ],
            "io.gitlab.librewolf-community" => vec![
                home.join(".var/app/io.gitlab.librewolf-community/config/librewolf/librewolf"),
                home.join(".var/app/io.gitlab.librewolf-community/.librewolf"),
            ],
            "app.zen_browser.zen" => vec![
                home.join(".var/app/app.zen_browser.zen/config/zen"),
                home.join(".var/app/app.zen_browser.zen/.zen"),
                home.join(".var/app/app.zen_browser.zen/zen"),
            ],
            _ => Vec::new(),
        },
        InstallKind::Native { exec } => {
            let identity = format!(
                "{} {}",
                browser.id.to_ascii_lowercase(),
                exec.to_ascii_lowercase()
            );
            if identity.contains("librewolf") {
                vec![
                    home.join(".config/librewolf/librewolf"),
                    home.join(".librewolf"),
                ]
            } else if identity.contains("zen") {
                vec![home.join(".config/zen"), home.join(".zen")]
            } else if identity.contains("firefox") {
                if identity.contains("/snap/bin/firefox")
                    || identity.contains("snap run firefox")
                    || browser.id.starts_with("firefox_firefox")
                {
                    vec![home.join("snap/firefox/common/.mozilla/firefox")]
                } else {
                    vec![
                        home.join(".config/mozilla/firefox"),
                        home.join(".mozilla/firefox"),
                    ]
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

/// A profile lock is live only while its owning process still exists.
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
    profile_running(&path)
}

fn profile_running(path: &Path) -> bool {
    if let Ok(link) = fs::read_link(path.join("lock")) {
        let link = link.to_string_lossy();
        if let Some((_, pid)) = link.rsplit_once(":+") {
            if let Ok(pid) = pid.parse::<u32>() {
                return pid > 0 && Path::new("/proc").join(pid.to_string()).exists();
            }
        }
    }
    // Firefox also locks .parentlock using fcntl. Mere file existence is
    // insufficient: the file remains after a crash.
    let Ok(file) = File::open(path.join(".parentlock")) else {
        return false;
    };
    let mut lock = libc::flock {
        l_type: libc::F_WRLCK as i16,
        l_whence: libc::SEEK_SET as i16,
        l_start: 0,
        l_len: 0,
        l_pid: 0,
    };
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) };
    result == 0 && lock.l_type != libc::F_UNLCK as i16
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
            assert_eq!(catalog_roots(&browser, home)[0], home.join(expected));
        }
    }

    #[test]
    fn prefers_xdg_catalog_and_falls_back_to_legacy() {
        let temp = temp_root("catalog");
        let home = temp.as_path();
        let browser = browser(
            "firefox",
            InstallKind::Native {
                exec: "firefox %U".into(),
            },
        );
        let dirs = Dirs {
            home: home.into(),
            config_home: home.join(".config"),
            state_home: home.join("state"),
            application_dirs: Vec::new(),
            in_flatpak: false,
        };
        for (root, name) in [
            (".mozilla/firefox", "Legacy"),
            (".config/mozilla/firefox", "XDG"),
        ] {
            let root = home.join(root);
            fs::create_dir_all(root.join("Profiles/p")).unwrap();
            fs::write(
                root.join("profiles.ini"),
                format!("[Profile0]\nName={name}\nIsRelative=1\nPath=Profiles/p\nDefault=1\n"),
            )
            .unwrap();
        }
        assert_eq!(profiles_for(&browser, &dirs)[0].display_name, "XDG");
        fs::remove_file(home.join(".config/mozilla/firefox/profiles.ini")).unwrap();
        assert_eq!(profiles_for(&browser, &dirs)[0].display_name, "Legacy");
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
        assert!(profile_running(&temp));
        fs::remove_file(&lock).unwrap();
        std::os::unix::fs::symlink("127.0.0.1:+2147483647", &lock).unwrap();
        assert!(!profile_running(&temp));
        fs::write(temp.join(".parentlock"), "").unwrap();
        assert!(!profile_running(&temp));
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
