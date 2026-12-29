use std::process::Command;
use std::{fs, path::Path, thread};

use linh_core::Browser;

use super::flatpak;
use super::LINH_DESKTOP_ID;

fn desktop_id() -> String {
    format!("{LINH_DESKTOP_ID}.desktop")
}

/// Runs `xdg-settings get default-web-browser`, returning the desktop id
/// it reports, if any.
pub fn current_default_browser_id() -> Option<String> {
    if flatpak::is_flatpak() {
        let home = std::env::var_os("HOME")?;
        return host_default_id(&Path::new(&home).join(".config/mimeapps.list"));
    }
    let output = Command::new("xdg-settings")
        .args(["get", "default-web-browser"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// Whether `xdg-settings` currently reports Linh as the default browser.
pub fn is_default_browser() -> Option<bool> {
    if flatpak::is_flatpak() {
        let home = std::env::var_os("HOME")?;
        let content = fs::read_to_string(Path::new(&home).join(".config/mimeapps.list")).ok()?;
        return sandbox_default_status(&content);
    }
    Some(current_default_browser_id().is_some_and(|id| is_linh_desktop_id(&id)))
}

fn sandbox_default_status(content: &str) -> Option<bool> {
    let (http, https) = parse_host_defaults(content);
    match (http, https) {
        (Some(http), Some(https)) => {
            Some(is_flatpak_linh_desktop_id(&http) && is_flatpak_linh_desktop_id(&https))
        }
        _ => None,
    }
}

fn host_default_id(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let (http, https) = parse_host_defaults(&content);
    match (http, https) {
        (Some(http), Some(https)) if http == https => Some(http),
        _ => None,
    }
}

fn parse_host_defaults(content: &str) -> (Option<String>, Option<String>) {
    let mut in_defaults = false;
    let (mut http, mut https) = (None, None);
    for line in content.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            in_defaults = line == "[Default Applications]";
            continue;
        }
        if !in_defaults || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let id = value.split(';').next().unwrap_or("").trim();
            if id.is_empty() {
                continue;
            }
            match key.trim() {
                "x-scheme-handler/http" => http = Some(id.to_string()),
                "x-scheme-handler/https" => https = Some(id.to_string()),
                _ => {}
            }
        }
    }
    (http, https)
}

/// Compares `id` (as reported by `xdg-settings get default-web-browser`)
/// against Linh's own desktop id exactly, not case-insensitively:
/// `xdg-settings` must report exactly `linh.desktop`, matching the
/// lowercase filename the RPM installs it under.
fn is_linh_desktop_id(id: &str) -> bool {
    id == desktop_id()
}

fn is_flatpak_linh_desktop_id(id: &str) -> bool {
    id == "dev.hieutk.linh.desktop" || id == "dev.tkhieu.linh.desktop"
}

/// Registers Linh as the default browser for `http`/`https`/`text/html`
/// via `xdg-settings` and `xdg-mime`, then re-checks the result.
pub fn set_default_browser() -> Result<(), String> {
    if flatpak::is_flatpak() {
        return open_host_settings_with(
            |cmd, args| {
                Command::new(cmd)
                    .args(args)
                    .status()
                    .is_ok_and(|s| s.success())
            },
            |cmd, args| {
                let mut child = Command::new(cmd).args(args).spawn()
                    .map_err(|e| format!("Could not open GNOME Default Apps: {e}. Open GNOME Settings and choose Linh for HTTP and HTTPS."))?;
                thread::spawn(move || {
                    let _ = child.wait();
                });
                Ok(())
            },
        );
    }
    run(
        "xdg-settings",
        &["set", "default-web-browser", &desktop_id()],
    )?;
    run(
        "xdg-mime",
        &[
            "default",
            &desktop_id(),
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html",
            "application/xhtml+xml",
        ],
    )?;
    if is_default_browser() == Some(true) {
        Ok(())
    } else {
        Err("xdg-settings did not confirm Linh as the default browser".to_string())
    }
}

fn open_host_settings_with(
    check: impl FnOnce(&str, &[&str]) -> bool,
    run: impl FnOnce(&str, &[&str]) -> Result<(), String>,
) -> Result<(), String> {
    if !check(
        "flatpak-spawn",
        &["--host", "which", "gnome-control-center"],
    ) {
        return Err("GNOME Settings is unavailable on the host. Open your system's Default Apps settings and choose Linh for HTTP and HTTPS.".into());
    }
    run(
        "flatpak-spawn",
        &["--host", "gnome-control-center", "default-apps"],
    )
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(cmd)
        .args(args)
        .status()
        .map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd} {args:?} exited with {status}"))
    }
}

/// True if `xdg_id` (as reported by `xdg-settings`) refers to `browser`
/// (i.e. `<browser.id>.desktop`, or the basename of its known desktop
/// file).
pub fn matches_desktop_id(browser: &Browser, xdg_id: &str) -> bool {
    if format!("{}.desktop", browser.id).eq_ignore_ascii_case(xdg_id) {
        return true;
    }
    if let Some(desktop_file) = &browser.desktop_file {
        if let Some(basename) = std::path::Path::new(desktop_file)
            .file_name()
            .and_then(|f| f.to_str())
        {
            return basename.eq_ignore_ascii_case(xdg_id);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use linh_core::{BrowserFamily, InstallKind};

    #[test]
    fn host_mimeapps_defaults_require_both_schemes() {
        let content = "[Added Associations]\nx-scheme-handler/http=other.desktop;\n[Default Applications]\nx-scheme-handler/http=dev.hieutk.linh.desktop;other.desktop;\nx-scheme-handler/https=dev.hieutk.linh.desktop;\n";
        let (http, https) = parse_host_defaults(content);
        assert_eq!(http.as_deref(), Some("dev.hieutk.linh.desktop"));
        assert_eq!(https.as_deref(), Some("dev.hieutk.linh.desktop"));
        assert!(is_flatpak_linh_desktop_id(http.as_deref().unwrap()));
        assert!(is_flatpak_linh_desktop_id(https.as_deref().unwrap()));
        assert_eq!(
            parse_host_defaults("[Default Applications]\nx-scheme-handler/http=other.desktop;").1,
            None
        );
        assert_eq!(sandbox_default_status(content), Some(true));
        assert_eq!(sandbox_default_status("[Default Applications]\nx-scheme-handler/http=other.desktop;\nx-scheme-handler/https=dev.hieutk.linh.desktop;"), Some(false));
        assert_eq!(
            sandbox_default_status(
                "[Default Applications]\nx-scheme-handler/http=dev.hieutk.linh.desktop;"
            ),
            None
        );
    }

    #[test]
    fn sandbox_opens_host_default_apps() {
        open_host_settings_with(
            |cmd, args| {
                assert_eq!(cmd, "flatpak-spawn");
                assert_eq!(args, ["--host", "which", "gnome-control-center"]);
                true
            },
            |cmd, args| {
                assert_eq!(cmd, "flatpak-spawn");
                assert_eq!(args, ["--host", "gnome-control-center", "default-apps"]);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            open_host_settings_with(
                |_, _| true,
                |_, _| Err("GNOME Settings is unavailable".into())
            ),
            Err("GNOME Settings is unavailable".into())
        );
        assert!(
            open_host_settings_with(|_, _| false, |_, _| panic!("must not launch"))
                .unwrap_err()
                .contains("unavailable on the host")
        );
    }

    #[test]
    fn exact_lowercase_desktop_id_matches() {
        assert!(is_linh_desktop_id("linh.desktop"));
    }

    #[test]
    fn differently_cased_desktop_id_does_not_match() {
        // `is_default_browser` must compare exactly, not case-insensitively:
        // `Linh.desktop` (the id used before the desktop file was renamed
        // to lowercase) must not be treated as a match.
        assert!(!is_linh_desktop_id("Linh.desktop"));
    }

    #[test]
    fn unrelated_desktop_id_does_not_match() {
        assert!(!is_linh_desktop_id("google-chrome.desktop"));
    }

    fn browser(id: &str, desktop_file: Option<&str>) -> Browser {
        Browser {
            id: id.to_string(),
            display_name: id.to_string(),
            family: BrowserFamily::Chromium,
            install: InstallKind::Native {
                exec: "/usr/bin/x %u".to_string(),
            },
            profiles: Vec::new(),
            supports_private: true,
            icon: None,
            desktop_file: desktop_file.map(str::to_string),
        }
    }

    #[test]
    fn matches_by_id_plus_desktop_suffix() {
        assert!(matches_desktop_id(
            &browser("google-chrome", None),
            "google-chrome.desktop"
        ));
    }

    #[test]
    fn matches_by_desktop_file_basename() {
        assert!(matches_desktop_id(
            &browser(
                "chrome",
                Some("/var/lib/flatpak/exports/share/applications/org.chromium.Chromium.desktop")
            ),
            "org.chromium.Chromium.desktop"
        ));
    }

    #[test]
    fn does_not_match_unrelated_id() {
        assert!(!matches_desktop_id(
            &browser("firefox", Some("/usr/share/applications/firefox.desktop")),
            "google-chrome.desktop"
        ));
    }
}
