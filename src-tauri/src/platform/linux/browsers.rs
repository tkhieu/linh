use linh_core::BrowserFamily;
use linh_core::{Browser, InstallKind};
use std::path::{Path, PathBuf};

use super::chromium;
use super::desktop;
use super::dirs::Dirs;
use super::firefox;
use super::scan;

/// Detects installed http(s)-capable browsers, their Chromium profiles,
/// and aliases for equivalent desktop entries.
pub fn detect_browsers_and_aliases(dirs: &Dirs) -> scan::BrowserDiscovery {
    let mut discovery = scan::scan_browser_discovery(dirs);
    add_snap_firefox(&mut discovery.browsers, dirs);
    populate_profiles(&mut discovery.browsers, dirs);
    discovery
}

/// Snap's exported Firefox entry uses an `env BAMF_DESKTOP_FILE_HINT=...`
/// wrapper, which the general Exec parser correctly rejects. Accept only
/// that exact, fixed wrapper and launch its known snap binary directly.
fn add_snap_firefox(browsers: &mut Vec<Browser>, dirs: &Dirs) {
    if browsers
        .iter()
        .any(|browser| browser.id == "firefox_firefox")
    {
        return;
    }
    let has_system_apps = dirs.application_dirs.iter().any(|dir| {
        dir == Path::new("/usr/share/applications")
            || dir == Path::new("/run/host/usr/share/applications")
    });
    let system_snap = if dirs.in_flatpak {
        PathBuf::from("/run/host/var/lib/snapd/desktop/applications")
    } else {
        PathBuf::from("/var/lib/snapd/desktop/applications")
    };
    let directories = has_system_apps
        .then_some(system_snap.as_path())
        .into_iter()
        .chain(dirs.application_dirs.iter().map(PathBuf::as_path));
    let entry = directories
        .filter_map(|dir| {
            desktop::parse_desktop_file(&dir.join("firefox_firefox.desktop"), "firefox_firefox")
        })
        .next_back();
    let Some(entry) = entry else { return };
    if entry.hidden
        || !entry
            .mime_types
            .iter()
            .any(|mime| mime == "x-scheme-handler/http" || mime == "x-scheme-handler/https")
    {
        return;
    }
    let tokens: Vec<_> = entry.exec.split_whitespace().collect();
    if tokens.len() != 4
        || tokens[0] != "env"
        || !tokens[1].starts_with("BAMF_DESKTOP_FILE_HINT=/")
        || tokens[2] != "/snap/bin/firefox"
        || !matches!(tokens[3], "%u" | "%U")
    {
        return;
    }
    browsers.push(Browser {
        id: entry.id,
        display_name: entry.name,
        family: BrowserFamily::Firefox,
        install: InstallKind::Native {
            exec: "/snap/bin/firefox %U".into(),
        },
        profiles: Vec::new(),
        supports_private: true,
        icon: entry.icon,
        desktop_file: Some(entry.path.to_string_lossy().into_owned()),
    });
    browsers.sort_by(|a, b| a.id.cmp(&b.id));
}

fn populate_profiles(browsers: &mut [linh_core::Browser], dirs: &Dirs) {
    for browser in browsers {
        if browser.family == BrowserFamily::Chromium {
            browser.profiles = chromium::profiles_for(browser, dirs);
        } else if browser.family == BrowserFamily::Firefox {
            browser.profiles = firefox::profiles_for(browser, dirs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn discovers_snap_wrapper_without_allowing_arbitrary_env_exec() {
        let root = std::env::temp_dir().join(format!("linh-snap-firefox-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let apps = root.join("applications");
        fs::create_dir_all(&apps).unwrap();
        fs::write(apps.join("firefox_firefox.desktop"), "[Desktop Entry]\nName=Firefox Snap\nExec=env BAMF_DESKTOP_FILE_HINT=/var/lib/snapd/desktop/applications/firefox_firefox.desktop /snap/bin/firefox %u\nMimeType=x-scheme-handler/http;\n").unwrap();
        let dirs = Dirs {
            home: root.join("home"),
            config_home: root.join("home/.config"),
            state_home: root.join("home/state"),
            application_dirs: vec![apps.clone()],
            in_flatpak: false,
        };
        let found = detect_browsers_and_aliases(&dirs);
        assert_eq!(found.browsers.len(), 1);
        assert_eq!(found.browsers[0].id, "firefox_firefox");
        assert_eq!(
            found.browsers[0].install,
            InstallKind::Native {
                exec: "/snap/bin/firefox %U".into()
            }
        );
        fs::write(apps.join("firefox_firefox.desktop"), "[Desktop Entry]\nName=Firefox Snap\nExec=env BAD=1 /snap/bin/firefox %u\nMimeType=x-scheme-handler/http;\n").unwrap();
        assert!(detect_browsers_and_aliases(&dirs).browsers.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
