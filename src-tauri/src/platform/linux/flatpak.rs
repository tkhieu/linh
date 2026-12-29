//! Detection and plumbing for running Linh inside a Flatpak sandbox.
//! Every function here is a no-op (or returns
//! `false`/the input unchanged) when [`is_flatpak`] is false, so
//! non-Flatpak behavior stays byte-for-byte unchanged.

use std::env;
use std::path::{Path, PathBuf};

use linh_core::LaunchCommand;
use url::Url;

/// Where the Flatpak `--filesystem=host-os:ro` permission exposes the
/// host's root filesystem read-only.
pub const HOST_ROOT: &str = "/run/host";

/// True when this process is running inside a Flatpak sandbox: either
/// `/.flatpak-info` exists (the file every Flatpak sandbox bind-mounts in),
/// or `FLATPAK_ID` is set (set by `flatpak run` itself). Checking both
/// means detection still works if either mechanism alone is ever
/// unavailable.
pub fn is_flatpak() -> bool {
    detect(
        Path::new("/.flatpak-info").is_file(),
        env::var_os("FLATPAK_ID").is_some(),
    )
}

/// The pure logic behind [`is_flatpak`], taking its inputs explicitly so
/// it's unit-tested without touching the real filesystem or environment.
fn detect(flatpak_info_exists: bool, flatpak_id_env_set: bool) -> bool {
    flatpak_info_exists || flatpak_id_env_set
}

/// Remaps `path` to its host-visible equivalent when `in_sandbox` is true.
/// Only `/usr/...` paths need remapping: they belong to the Flatpak
/// runtime inside the sandbox (never the host's `/usr`), so the host's
/// copy is only reachable under [`HOST_ROOT`] (the `--filesystem=host-os:ro`
/// permission). Every other path (the user's own XDG dirs, and the
/// Flatpak-exports dirs under `/var/lib/flatpak/exports` or
/// `~/.local/share/flatpak/exports`) is already exposed at its literal
/// path by its own, narrower `--filesystem=` permission, so it is
/// returned unchanged. A no-op (returns `path` unchanged) when
/// `in_sandbox` is false.
pub fn host_path(path: &Path, in_sandbox: bool) -> PathBuf {
    host_path_with_root(path, in_sandbox, Path::new(HOST_ROOT))
}

pub(crate) fn host_path_with_root(path: &Path, in_sandbox: bool, root: &Path) -> PathBuf {
    if !in_sandbox {
        return path.to_path_buf();
    }
    match path.strip_prefix("/usr") {
        Ok(rest) => root.join("usr").join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// Wraps `cmd` to run on the host via `flatpak-spawn --host` when
/// `in_sandbox` is true — the single point every launch (native `Exec=`
/// browsers, Flatpak browsers via `flatpak run`, app-handler launches for
/// Teams/Zoom) passes through, so routing, profiles, private windows and
/// fallback all inherit it automatically. `flatpak-spawn` takes the
/// target program and its argv directly (never a shell), so this stays
/// just as argv-safe as the command it wraps. A no-op (returns `cmd`
/// unchanged) when `in_sandbox` is false.
pub fn wrap_for_sandbox(cmd: LaunchCommand, in_sandbox: bool) -> LaunchCommand {
    if !in_sandbox {
        return cmd;
    }
    let mut args = vec!["--host".to_string(), cmd.program];
    args.extend(cmd.args);
    LaunchCommand {
        program: "flatpak-spawn".to_string(),
        args,
    }
}

/// The document portal mounts the same FUSE documents on the host under
/// $XDG_RUNTIME_DIR/doc and in the sandbox under /run/flatpak/doc.
pub fn host_document_url(raw: &str, runtime_dir: &Path) -> String {
    let Ok(mut url) = Url::parse(raw) else {
        return raw.to_string();
    };
    if url.scheme() != "file" {
        return raw.to_string();
    }
    let Ok(path) = url.to_file_path() else {
        return raw.to_string();
    };
    let Ok(suffix) = path.strip_prefix("/run/flatpak/doc") else {
        return raw.to_string();
    };
    let query = url.query().map(str::to_string);
    let fragment = url.fragment().map(str::to_string);
    let Ok(host_url) = Url::from_file_path(runtime_dir.join("doc").join(suffix)) else {
        return raw.to_string();
    };
    url = host_url;
    url.set_query(query.as_deref());
    url.set_fragment(fragment.as_deref());
    url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use linh_core::{Browser, BrowserFamily, InstallKind, Target};

    #[test]
    fn portal_document_url_uses_host_mount_and_keeps_suffix() {
        let url = "file:///run/flatpak/doc/abc/Ti%E1%BA%BFng%20Vi%E1%BB%87t.html?q=1#part";
        assert_eq!(
            host_document_url(url, Path::new("/run/user/1000")),
            "file:///run/user/1000/doc/abc/Ti%E1%BA%BFng%20Vi%E1%BB%87t.html?q=1#part"
        );
    }

    #[test]
    fn core_profile_private_command_survives_host_wrap() {
        let browser = Browser {
            id: "chrome".into(),
            display_name: "Chrome".into(),
            family: BrowserFamily::Chromium,
            install: InstallKind::Native {
                exec: "/usr/bin/chrome %U".into(),
            },
            profiles: Vec::new(),
            supports_private: true,
            icon: None,
            desktop_file: None,
        };
        let target = Target {
            browser: "chrome".into(),
            profile: Some("Work".into()),
            private: true,
        };
        let url = "https://example.com/a b?x=1&y=2;quote='yes'";
        let built = linh_core::build_launch_command(&browser, &target, url).unwrap();
        let wrapped = wrap_for_sandbox(built, true);
        assert_eq!(
            wrapped.args,
            [
                "--host",
                "/usr/bin/chrome",
                "--profile-directory=Work",
                "--incognito",
                url
            ]
        );
    }

    #[test]
    fn flatpak_info_file_alone_is_detected() {
        assert!(detect(true, false));
    }

    #[test]
    fn flatpak_id_env_alone_is_detected() {
        assert!(detect(false, true));
    }

    #[test]
    fn neither_signal_present_is_not_flatpak() {
        assert!(!detect(false, false));
    }

    #[test]
    fn both_signals_present_is_still_flatpak() {
        assert!(detect(true, true));
    }

    #[test]
    fn host_path_is_noop_outside_sandbox() {
        assert_eq!(
            host_path(Path::new("/usr/share/applications"), false),
            PathBuf::from("/usr/share/applications")
        );
    }

    #[test]
    fn host_path_remaps_usr_paths_inside_sandbox() {
        assert_eq!(
            host_path(Path::new("/usr/share/applications"), true),
            PathBuf::from("/run/host/usr/share/applications")
        );
        assert_eq!(
            host_path(Path::new("/usr/share/icons"), true),
            PathBuf::from("/run/host/usr/share/icons")
        );
        assert_eq!(
            host_path(Path::new("/usr/local/share/applications"), true),
            PathBuf::from("/run/host/usr/local/share/applications")
        );
    }

    #[test]
    fn host_mapping_accepts_a_test_root() {
        assert_eq!(
            host_path_with_root(
                Path::new("/usr/bin/browser"),
                true,
                Path::new("/tmp/test-host")
            ),
            PathBuf::from("/tmp/test-host/usr/bin/browser")
        );
    }

    #[test]
    fn host_path_leaves_non_usr_paths_unchanged_inside_sandbox() {
        // These are already exposed at their literal path by their own
        // narrower `--filesystem=` permission (xdg-data/..., the
        // flatpak-exports dirs), not via `host-os`.
        assert_eq!(
            host_path(
                Path::new("/var/lib/flatpak/exports/share/applications"),
                true
            ),
            PathBuf::from("/var/lib/flatpak/exports/share/applications")
        );
        assert_eq!(
            host_path(Path::new("/home/u/.local/share/applications"), true),
            PathBuf::from("/home/u/.local/share/applications")
        );
    }

    #[test]
    fn wrap_for_sandbox_is_noop_outside_sandbox() {
        let cmd = LaunchCommand {
            program: "/usr/bin/google-chrome-stable".to_string(),
            args: vec!["https://example.com".to_string()],
        };
        assert_eq!(wrap_for_sandbox(cmd.clone(), false), cmd);
    }

    #[test]
    fn wrap_for_sandbox_prefixes_flatpak_spawn_host() {
        let cmd = LaunchCommand {
            program: "/usr/bin/google-chrome-stable".to_string(),
            args: vec!["--incognito".to_string(), "https://example.com".to_string()],
        };
        let wrapped = wrap_for_sandbox(cmd, true);
        assert_eq!(wrapped.program, "flatpak-spawn");
        assert_eq!(
            wrapped.args,
            vec![
                "--host".to_string(),
                "/usr/bin/google-chrome-stable".to_string(),
                "--incognito".to_string(),
                "https://example.com".to_string(),
            ]
        );
    }

    #[test]
    fn wrap_for_sandbox_handles_flatpak_browser_run_command() {
        // A Flatpak browser's own `LaunchCommand` is already
        // `flatpak run <id> ...`; wrapping it must produce
        // `flatpak-spawn --host flatpak run <id> ...`, not try to
        // collapse the two `flatpak` invocations into one.
        let cmd = LaunchCommand {
            program: "flatpak".to_string(),
            args: vec![
                "run".to_string(),
                "org.mozilla.firefox".to_string(),
                "https://example.com".to_string(),
            ],
        };
        let wrapped = wrap_for_sandbox(cmd, true);
        assert_eq!(wrapped.program, "flatpak-spawn");
        assert_eq!(
            wrapped.args,
            vec![
                "--host".to_string(),
                "flatpak".to_string(),
                "run".to_string(),
                "org.mozilla.firefox".to_string(),
                "https://example.com".to_string(),
            ]
        );
    }

    #[test]
    fn wrap_for_sandbox_preserves_urls_with_special_characters_argv_safe() {
        // Each argv element stays a single, distinct element — never
        // concatenated into a shell string — so a URL with spaces, `&`,
        // or `;` can't be split or reinterpreted by whatever runs
        // `flatpak-spawn`'s argv.
        let url = "https://example.com/?q=a b&c=d;quote=\"hello\"";
        let cmd = LaunchCommand {
            program: "/usr/bin/google-chrome-stable".to_string(),
            args: vec![
                "--profile-directory=Work".to_string(),
                "--incognito".to_string(),
                url.to_string(),
            ],
        };
        let wrapped = wrap_for_sandbox(cmd, true);
        assert_eq!(
            wrapped.args,
            vec![
                "--host".to_string(),
                "/usr/bin/google-chrome-stable".to_string(),
                "--profile-directory=Work".to_string(),
                "--incognito".to_string(),
                url.to_string(),
            ]
        );
        assert_eq!(
            wrapped.args.last().unwrap(),
            url,
            "the URL must survive as one untouched argv element"
        );
    }
}
