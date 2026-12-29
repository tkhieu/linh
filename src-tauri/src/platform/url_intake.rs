use std::io::Read;
use std::path::{Path, PathBuf};
use url::Url;

/// Extensions safe to hand to a browser as an explicit local document.
/// This is deliberately independent of OS file-association registration.
pub const BROWSER_FILE_EXTENSIONS: &[&str] = &[
    "html", "htm", "xhtml", "xht", "shtml", "mht", "mhtml", "svg", "pdf", "xml", "txt", "json",
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico", "mp3", "m4a", "aac", "ogg", "oga",
    "wav", "flac", "mp4", "m4v", "webm", "ogv", "mov",
];

#[derive(Debug, PartialEq, Eq)]
pub enum LaunchInput {
    Settings,
    Route(String),
    Rejected(String),
}

fn allowed_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            BROWSER_FILE_EXTENSIONS
                .iter()
                .any(|item| ext.eq_ignore_ascii_case(item))
        })
}

fn forbidden_path_prefix(raw: &str) -> bool {
    raw.starts_with("//")
        || raw.starts_with("\\\\")
        || raw.starts_with("\\\\?\\")
        || raw.starts_with("\\\\.\\")
}

fn validate_file(path: &Path) -> Result<(), String> {
    if !allowed_extension(path) {
        return Err("file type is not browser-viewable".into());
    }
    let target = path
        .canonicalize()
        .map_err(|err| format!("cannot access file: {err}"))?;
    if !target.is_file() {
        return Err("path is not a regular file".into());
    }
    if !allowed_extension(&target) {
        return Err("resolved file type is not browser-viewable".into());
    }
    let mut signature = [0u8; 4];
    let read = std::fs::File::open(&target)
        .and_then(|mut file| file.read(&mut signature))
        .map_err(|err| format!("cannot read file: {err}"))?;
    if (read >= 2 && matches!(&signature[..2], b"#!" | b"MZ"))
        || (read >= 4
            && matches!(
                &signature,
                b"\x7fELF"
                    | b"\xfe\xed\xfa\xce"
                    | b"\xfe\xed\xfa\xcf"
                    | b"\xcf\xfa\xed\xfe"
                    | b"\xce\xfa\xed\xfe"
            ))
    {
        return Err("executable or script content is not browser-viewable".into());
    }
    Ok(())
}

pub fn normalize_routable_url(arg: &str, cwd: &Path) -> Result<String, String> {
    if arg.is_empty() || arg.starts_with('-') {
        return Err("empty argument or command-line flag".into());
    }
    if forbidden_path_prefix(arg) {
        return Err("network or device paths are not supported".into());
    }
    #[cfg(target_os = "windows")]
    if arg.as_bytes().get(1) == Some(&b':')
        && arg
            .as_bytes()
            .get(2)
            .is_some_and(|c| *c == b'\\' || *c == b'/')
    {
        let path = PathBuf::from(arg);
        validate_file(&path)?;
        return Url::from_file_path(path)
            .map(|url| url.to_string())
            .map_err(|_| "invalid Windows drive path".into());
    }
    if let Ok(url) = Url::parse(arg) {
        return match url.scheme() {
            "http" | "https" => Ok(url.to_string()),
            "file" => {
                if url
                    .host_str()
                    .is_some_and(|host| !host.is_empty() && host != "localhost")
                {
                    return Err("remote file hosts are not supported".into());
                }
                if url.path().starts_with("//") {
                    return Err("network file paths are not supported".into());
                }
                #[cfg(target_os = "windows")]
                if url.path().to_ascii_lowercase().starts_with("/%5c%5c") {
                    return Err("network file paths are not supported".into());
                }
                let path = url.to_file_path().map_err(|_| "invalid file URL")?;
                validate_file(&path)?;
                Ok(url.to_string())
            }
            _ => Err("URL scheme is not supported".into()),
        };
    }
    if arg.contains("://") {
        return Err("invalid URL".into());
    }
    // A drive path must be interpreted by Windows, never as a relative Unix name.
    #[cfg(not(target_os = "windows"))]
    if arg.as_bytes().get(1) == Some(&b':') {
        return Err("Windows drive path on a non-Windows host".into());
    }
    let path = PathBuf::from(arg);
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    validate_file(&path)?;
    Url::from_file_path(path)
        .map(|url| url.to_string())
        .map_err(|_| "invalid local file path".into())
}

/// Rechecks a normalized URL at the routing boundary.
pub fn filter_routable_url(arg: &str) -> Option<String> {
    normalize_routable_url(arg, &std::env::current_dir().ok()?).ok()
}

/// Classify process argv, excluding argv[0] and flags. A rejected positional
/// argument is distinct from a launch with no document.
pub fn select_launch(args: &[String], cwd: &Path) -> LaunchInput {
    let mut rejected = None;
    for arg in args.iter().skip(1).filter(|arg| !arg.starts_with('-')) {
        match normalize_routable_url(arg, cwd) {
            Ok(url) => return LaunchInput::Route(url),
            Err(reason) => {
                if rejected.is_none() {
                    rejected = Some(format!("{arg}: {reason}"));
                }
            }
        }
    }
    rejected.map_or(LaunchInput::Settings, LaunchInput::Rejected)
}

pub fn normalize_process_args(mut args: Vec<String>, cwd: &Path) -> Vec<String> {
    for arg in args.iter_mut().skip(1).filter(|arg| !arg.starts_with('-')) {
        if let Ok(url) = normalize_routable_url(arg, cwd) {
            *arg = url;
        } else if Url::parse(arg).is_err() && !arg.contains("://") && !forbidden_path_prefix(arg) {
            let path = PathBuf::from(arg.as_str());
            if !path.is_absolute() {
                *arg = cwd.join(path).to_string_lossy().into_owned();
            }
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https() {
        assert_eq!(
            filter_routable_url("http://example.com"),
            Some("http://example.com/".into())
        );
        assert_eq!(
            filter_routable_url("https://example.com/path?q=1"),
            Some("https://example.com/path?q=1".into())
        );
    }

    #[test]
    fn local_names_are_encoded_and_validated() {
        let dir = std::env::temp_dir().join(format!("linh-intake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(not(target_os = "windows"))]
        let filename = "Tiếng Việt #?% .HTML";
        #[cfg(target_os = "windows")]
        let filename = "Tiếng Việt #% .HTML";
        let path = dir.join(filename);
        std::fs::write(&path, "<html></html>").unwrap();
        let expected = Url::from_file_path(&path).unwrap().to_string();
        assert_eq!(
            normalize_routable_url(path.to_str().unwrap(), &dir).unwrap(),
            expected
        );
        assert_eq!(
            normalize_routable_url(path.file_name().unwrap().to_str().unwrap(), &dir).unwrap(),
            expected
        );
        let forwarded = normalize_process_args(
            vec![
                "linh".into(),
                path.file_name().unwrap().to_string_lossy().into_owned(),
            ],
            &dir,
        );
        assert_eq!(
            select_launch(&forwarded, Path::new("/")),
            LaunchInput::Route(expected.clone())
        );
        let missing = normalize_process_args(vec!["linh".into(), "missing.html".into()], &dir);
        assert_eq!(missing[1], dir.join("missing.html").to_string_lossy());
        assert!(matches!(
            select_launch(&missing, Path::new("/")),
            LaunchInput::Rejected(_)
        ));
        assert_eq!(
            normalize_routable_url(&format!("{expected}?q=1#part"), &dir).unwrap(),
            format!("{expected}?q=1#part")
        );
        let localhost = expected.replacen("file://", "file://localhost", 1);
        assert!(normalize_routable_url(&localhost, &dir).is_ok());
        assert!(normalize_routable_url("file://otherhost/tmp/test.html", &dir).is_err());
        assert!(normalize_routable_url("//server/share/test.html", &dir).is_err());
        assert!(normalize_routable_url("\\\\server\\share\\test.html", &dir).is_err());
        assert!(normalize_routable_url("missing.html", &dir).is_err());
        std::fs::write(dir.join("script.sh"), "echo hi").unwrap();
        assert!(normalize_routable_url("script.sh", &dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flags_and_argv_zero_are_not_documents() {
        let args = vec!["/tmp/document.html".into(), "--flag".into()];
        assert_eq!(
            select_launch(&args, Path::new("/tmp")),
            LaunchInput::Settings
        );
    }

    #[test]
    fn later_routable_argument_wins_over_earlier_rejection() {
        let args = vec![
            "linh".into(),
            "missing.html".into(),
            "https://example.com".into(),
        ];
        assert_eq!(
            select_launch(&args, Path::new("/tmp")),
            LaunchInput::Route("https://example.com/".into())
        );
        let normalized = normalize_process_args(args, Path::new("/tmp"));
        assert_eq!(
            select_launch(&normalized, Path::new("/")),
            LaunchInput::Route("https://example.com/".into())
        );
        let dir = std::env::temp_dir().join(format!("linh-first-route-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("first.html");
        std::fs::write(&file, "<!doctype html>").unwrap();
        let expected = Url::from_file_path(&file).unwrap().to_string();
        let args = vec![
            "linh".into(),
            "missing.html".into(),
            "first.html".into(),
            "https://example.com".into(),
        ];
        assert_eq!(
            select_launch(&args, &dir),
            LaunchInput::Route(expected.clone())
        );
        let normalized = normalize_process_args(args, &dir);
        assert_eq!(
            select_launch(&normalized, Path::new("/")),
            LaunchInput::Route(expected)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn execute_bit_on_html_does_not_reject_document() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("linh-exec-html-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mounted.html");
        std::fs::write(&path, "<html>mounted</html>").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(normalize_routable_url(path.to_str().unwrap(), &dir).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_file_url_unc_forms() {
        assert!(normalize_routable_url("file:////server/share/x.html", Path::new("/")).is_err());
        #[cfg(target_os = "windows")]
        assert!(
            normalize_routable_url("file:///%5C%5Cserver/share/x.html", Path::new("/")).is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_target_extension_is_checked() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("linh-symlink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("script.sh"), "echo hi").unwrap();
        symlink(dir.join("script.sh"), dir.join("deceptive.html")).unwrap();
        assert!(normalize_routable_url("deceptive.html", &dir).is_err());
        std::fs::write(dir.join("real.HTML"), "<!doctype html>").unwrap();
        symlink(dir.join("real.HTML"), dir.join("alias.html")).unwrap();
        assert!(normalize_routable_url("alias.html", &dir).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn content_signature_rejects_renamed_scripts_and_executables() {
        let dir = std::env::temp_dir().join(format!("linh-executable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("script.html"), "#!/bin/sh\necho hi").unwrap();
        assert!(normalize_routable_url("script.html", &dir).is_err());
        std::fs::write(dir.join("binary.html"), b"MZ\0\0payload").unwrap();
        assert!(normalize_routable_url("binary.html", &dir).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("executable.html");
            std::fs::write(&path, "<!doctype html>").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(normalize_routable_url("executable.html", &dir).is_ok());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn drive_path_is_one_file_url_and_unc_is_rejected() {
        let dir = std::env::temp_dir();
        let path = dir.join("drive test.html");
        std::fs::write(&path, "ok").unwrap();
        assert_eq!(
            normalize_routable_url(path.to_str().unwrap(), &dir).unwrap(),
            Url::from_file_path(&path).unwrap().to_string()
        );
        assert!(normalize_routable_url(r"\\server\share\doc.html", &dir).is_err());
        assert!(normalize_routable_url(r"\\?\C:\doc.html", &dir).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
