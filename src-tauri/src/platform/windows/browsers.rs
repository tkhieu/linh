use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use linh_core::{Browser, BrowserFamily, InstallKind};
use winreg::enums::KEY_READ;
use winreg::RegKey;

use crate::platform::chromium_profiles::read_profiles;

use super::command::parse_registry_command;
use super::dirs::Dirs;
use super::firefox;
use super::registry::{classes_root, current_user, local_machine, read_string};

const CLIENTS: [&str; 2] = [
    r"SOFTWARE\Clients\StartMenuInternet",
    r"SOFTWARE\WOW6432Node\Clients\StartMenuInternet",
];

fn classify(name: &str, exe: &str) -> (BrowserFamily, bool) {
    let name = name.to_ascii_lowercase();
    let exe = exe.to_ascii_lowercase();
    let zen = name.contains("zen browser")
        || name.contains("zenbrowser")
        || exe.ends_with("\\zen.exe")
        || exe.ends_with("/zen.exe");
    if name.contains("firefox")
        || name.contains("librewolf")
        || zen
        || exe.contains("librewolf.exe")
        || exe.contains("firefox.exe")
    {
        (BrowserFamily::Firefox, true)
    } else if [
        "chrome", "chromium", "edge", "brave", "vivaldi", "opera", "yandex", "thorium",
    ]
    .iter()
    .any(|s| name.contains(s))
    {
        (BrowserFamily::Chromium, true)
    } else {
        (BrowserFamily::Other, false)
    }
}

fn profile_root(id: &str, dirs: &Dirs) -> Option<PathBuf> {
    let id = id.to_ascii_lowercase();
    let base = if id.contains("opera") {
        &dirs.config_home
    } else {
        &dirs.state_home
    };
    let subpath = if id.contains("chrome sxs") || id.contains("chrome canary") {
        "Google/Chrome SxS/User Data"
    } else if id.contains("chrome dev") {
        "Google/Chrome Dev/User Data"
    } else if id.contains("chrome beta") {
        "Google/Chrome Beta/User Data"
    } else if id.contains("chrome") {
        "Google/Chrome/User Data"
    } else if id.contains("edge beta") {
        "Microsoft/Edge Beta/User Data"
    } else if id.contains("edge dev") {
        "Microsoft/Edge Dev/User Data"
    } else if id.contains("edge") {
        "Microsoft/Edge/User Data"
    } else if id.contains("brave") {
        "BraveSoftware/Brave-Browser/User Data"
    } else if id.contains("vivaldi") {
        "Vivaldi/User Data"
    } else if id.contains("chromium") {
        "Chromium/User Data"
    } else if id.contains("opera gx") {
        "Opera Software/Opera GX Stable"
    } else if id.contains("opera") {
        "Opera Software/Opera Stable"
    } else if id.contains("yandex") {
        "Yandex/YandexBrowser/User Data"
    } else if id.contains("thorium") {
        "Thorium/User Data"
    } else {
        return None;
    };
    Some(base.parent()?.join(subpath))
}

fn choose_launch_command(
    https_progid: Option<&str>,
    start_menu_command: Option<String>,
    read_progid_command: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    // StartMenuInternet's open command launches the browser UI; the HTTPS
    // capability points to the ProgID command used for URL handoff.
    // https://learn.microsoft.com/windows/win32/shell/default-programs
    match https_progid.filter(|id| !id.is_empty() && !id.contains(['\\', '/'])) {
        Some(id) => read_progid_command(id),
        None => start_menu_command,
    }
}

fn scan_root(root: &RegKey, prefix: &str, dirs: &Dirs, results: &mut BTreeMap<String, Browser>) {
    let Ok(clients) = root.open_subkey_with_flags(prefix, KEY_READ) else {
        return;
    };
    for key in clients.enum_keys().flatten() {
        if key.eq_ignore_ascii_case("linh") {
            continue;
        }
        let path = format!(r"{prefix}\{key}");
        let https_progid = read_string(
            root,
            &format!(r"{path}\Capabilities\URLAssociations"),
            "https",
        );
        let start_menu_command = read_string(root, &format!(r"{path}\shell\open\command"), "");
        let Some(command) =
            choose_launch_command(https_progid.as_deref(), start_menu_command, |id| {
                read_string(&classes_root(), &format!(r"{id}\shell\open\command"), "")
            })
        else {
            continue;
        };
        let Some((exe, _)) = parse_registry_command(&command) else {
            continue;
        };
        if !Path::new(&exe).is_file() {
            continue;
        }
        let display_name = read_string(root, &path, "")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| key.clone());
        let identity = format!("{key} {display_name} {exe}");
        let (family, supports_private) = classify(&format!("{key} {display_name}"), &exe);
        let icon = read_string(root, &format!(r"{path}\DefaultIcon"), "").or(Some(exe));
        let mut browser = Browser {
            id: key.to_ascii_lowercase(),
            display_name,
            family,
            install: InstallKind::Native { exec: command },
            profiles: Vec::new(),
            supports_private,
            icon,
            desktop_file: None,
        };
        if family == BrowserFamily::Chromium {
            if let Some(root) = profile_root(&key, dirs) {
                browser.profiles = read_profiles(&root.join("Local State"));
            }
        } else if family == BrowserFamily::Firefox {
            browser.profiles = firefox::profiles_for(&identity, dirs);
        }
        results.insert(browser.id.clone(), browser);
    }
}

pub fn detect_browsers(dirs: &Dirs) -> Vec<Browser> {
    let mut results = BTreeMap::new();
    for prefix in CLIENTS {
        scan_root(&local_machine(), prefix, dirs, &mut results);
    }
    for prefix in CLIENTS {
        scan_root(&current_user(), prefix, dirs, &mut results);
    }
    results.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn profile_roots_and_local_state_include_roaming_opera_exception() {
        let root = std::env::temp_dir().join(format!(
            "linh-windows-chromium-roots-{}",
            std::process::id()
        ));
        let dirs = Dirs {
            config_home: root.join("Roaming/Linh"),
            state_home: root.join("Local/Linh"),
        };
        for (id, relative) in [
            ("Google Chrome Dev", "Local/Google/Chrome Dev/User Data"),
            ("Google Chrome Beta", "Local/Google/Chrome Beta/User Data"),
            ("Google Chrome SxS", "Local/Google/Chrome SxS/User Data"),
            ("Microsoft Edge Beta", "Local/Microsoft/Edge Beta/User Data"),
            ("Microsoft Edge Dev", "Local/Microsoft/Edge Dev/User Data"),
            ("Chromium", "Local/Chromium/User Data"),
            ("Opera Stable", "Roaming/Opera Software/Opera Stable"),
            ("Opera GX Stable", "Roaming/Opera Software/Opera GX Stable"),
            ("Yandex Browser", "Local/Yandex/YandexBrowser/User Data"),
            ("Thorium", "Local/Thorium/User Data"),
        ] {
            let expected = root.join(relative);
            assert_eq!(profile_root(id, &dirs), Some(expected.clone()), "{id}");
            fs::create_dir_all(&expected).unwrap();
            fs::write(
                expected.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{"name":"Fixture"}}}}"#,
            )
            .unwrap();
            assert_eq!(
                read_profiles(&expected.join("Local State"))[0].display_name,
                "Fixture",
                "{id}"
            );
        }
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn absent_and_malformed_local_state_have_no_profiles() {
        let root =
            std::env::temp_dir().join(format!("linh-windows-chromium-bad-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("Local State");
        assert!(read_profiles(&path).is_empty());
        fs::write(&path, "not json").unwrap();
        assert!(read_profiles(&path).is_empty());
        fs::remove_dir_all(&root).ok();
    }
    #[test]
    fn known_browser_families() {
        for name in [
            "Google Chrome",
            "Microsoft Edge",
            "Brave",
            "Vivaldi",
            "Opera",
            "Opera GX",
            "Yandex Browser",
            "Thorium",
        ] {
            assert_eq!(classify(name, ""), (BrowserFamily::Chromium, true));
        }
        for name in [
            "Mozilla Firefox",
            "Firefox Developer Edition",
            "Firefox Nightly",
            "Firefox ESR",
            "LibreWolf",
            "Zen Browser",
        ] {
            assert_eq!(classify(name, ""), (BrowserFamily::Firefox, true));
        }
        assert_eq!(
            classify("Browser", r"C:\Program Files\Zen Browser\zen.exe"),
            (BrowserFamily::Firefox, true)
        );
        assert_eq!(classify("Waterfox", ""), (BrowserFamily::Other, false));
        assert_eq!(
            classify("Citizen Browser", ""),
            (BrowserFamily::Other, false)
        );
        assert_eq!(classify("Some Browser", ""), (BrowserFamily::Other, false));
    }

    #[test]
    fn https_progid_command_takes_precedence_over_start_menu() {
        let command = choose_launch_command(
            Some("ChromeHTML"),
            Some(r#""C:\chrome.exe""#.into()),
            |id| {
                assert_eq!(id, "ChromeHTML");
                Some(r#""C:\chrome.exe" --single-argument "%1""#.into())
            },
        );
        assert_eq!(
            command.as_deref(),
            Some(r#""C:\chrome.exe" --single-argument "%1""#)
        );
    }

    #[test]
    fn start_menu_fallback_only_when_https_progid_is_absent() {
        let fallback = Some(r#""C:\chrome.exe""#.to_string());
        assert_eq!(
            choose_launch_command(None, fallback.clone(), |_| panic!("no ProgID lookup")),
            fallback
        );
        assert_eq!(
            choose_launch_command(Some("ChromeHTML"), fallback, |_| None),
            None
        );
    }
}
