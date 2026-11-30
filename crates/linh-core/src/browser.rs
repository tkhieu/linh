use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Browser engine family, which determines which launch flags apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserFamily {
    Chromium,
    Firefox,
    Other,
}

/// The location a browser uses to select a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ProfileKind {
    ChromiumDir(String),
    FirefoxPath(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileIdError {
    #[error("profile id is empty")]
    Empty,
    #[error("unknown profile id prefix: {0}")]
    UnknownPrefix(String),
    #[error("Firefox profile path must be absolute: {0}")]
    InvalidFirefoxPath(String),
    #[error("Firefox profile path is not valid UTF-8")]
    NonUtf8Path,
}

impl ProfileKind {
    pub const FIREFOX_PREFIX: &'static str = "firefox-path:";

    /// Chromium ids intentionally remain the original bare directory names.
    pub fn id(&self) -> Result<String, ProfileIdError> {
        match self {
            Self::ChromiumDir(dir) => {
                if dir.is_empty() {
                    return Err(ProfileIdError::Empty);
                }
                if let Some((prefix, _)) = dir.split_once(':') {
                    return Err(ProfileIdError::UnknownPrefix(prefix.to_string()));
                }
                Ok(dir.clone())
            }
            Self::FirefoxPath(path) => {
                let path = path.to_str().ok_or(ProfileIdError::NonUtf8Path)?;
                if !is_absolute_profile_path(path) {
                    return Err(ProfileIdError::InvalidFirefoxPath(path.to_string()));
                }
                Ok(format!("{}{path}", Self::FIREFOX_PREFIX))
            }
        }
    }

    pub fn from_id(id: &str) -> Result<Self, ProfileIdError> {
        if let Some(path) = id.strip_prefix(Self::FIREFOX_PREFIX) {
            if !is_absolute_profile_path(path) {
                return Err(ProfileIdError::InvalidFirefoxPath(path.to_string()));
            }
            return Ok(Self::FirefoxPath(PathBuf::from(path)));
        }
        if id.is_empty() {
            return Err(ProfileIdError::Empty);
        }
        if let Some((prefix, _)) = id.split_once(':') {
            return Err(ProfileIdError::UnknownPrefix(prefix.to_string()));
        }
        Ok(Self::ChromiumDir(id.to_string()))
    }
}

// Recognize both Unix and Windows absolute paths on every host, so ids can
// round-trip through config and tests without depending on the current OS.
fn is_absolute_profile_path(path: &str) -> bool {
    if path.contains('\0') || path.is_empty() {
        return false;
    }
    let bytes = path.as_bytes();
    path.starts_with('/')
        || Path::new(path).is_absolute()
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

/// A browser profile with its persistent target id and display name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserProfile {
    pub id: String,
    pub kind: ProfileKind,
    pub display_name: String,
}

impl BrowserProfile {
    pub fn chromium(dir: String, display_name: String) -> Self {
        let kind = ProfileKind::ChromiumDir(dir.clone());
        Self {
            id: kind.id().unwrap_or(dir),
            kind,
            display_name,
        }
    }

    pub fn firefox(path: PathBuf, display_name: String) -> Result<Self, ProfileIdError> {
        let kind = ProfileKind::FirefoxPath(path);
        Ok(Self {
            id: kind.id()?,
            kind,
            display_name,
        })
    }
}

/// How the browser is installed on this system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    /// A natively installed binary; `exec` is the `Exec=` line from its
    /// `.desktop` file (which may include field codes such as `%u`).
    Native { exec: String },
    /// A Flatpak application, launched via `flatpak run <app_id>`.
    Flatpak { app_id: String },
}

/// A detected, installed browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Browser {
    pub id: String,
    pub display_name: String,
    pub family: BrowserFamily,
    pub install: InstallKind,
    #[serde(default)]
    pub profiles: Vec<BrowserProfile>,
    pub supports_private: bool,
    /// The `Icon=` value from the browser's `.desktop` file, if known.
    /// Used to expand the `%i` field code (`--icon <value>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The path to the browser's own `.desktop` file, if known. Used to
    /// expand the `%k` field code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_file: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_ids_round_trip_across_platform_path_syntax() {
        for dir in ["Default", "Profile 1"] {
            let kind = ProfileKind::ChromiumDir(dir.to_string());
            assert_eq!(kind.id().unwrap(), dir);
            assert_eq!(ProfileKind::from_id(dir).unwrap(), kind);
        }
        for path in [
            "/home/Zoë/Firefox Profiles/仕事 🦊",
            "/Users/Name/Library/Application Support/Firefox/Profiles/😀",
            r"C:\Users\Zoë\AppData\Roaming\Mozilla\Firefox\Profiles\仕事 🦊",
            r"\\server\share\Firefox Profiles\😀",
        ] {
            let kind = ProfileKind::FirefoxPath(PathBuf::from(path));
            let id = kind.id().unwrap();
            assert_eq!(id, format!("firefox-path:{path}"));
            assert_eq!(ProfileKind::from_id(&id).unwrap(), kind);
        }
    }

    #[test]
    fn malformed_ids_are_errors() {
        for id in [
            "",
            "other:/absolute/path",
            "firefox-path:",
            "firefox-path:relative/path",
            "C:\\relative",
        ] {
            assert!(ProfileKind::from_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn profile_payload_has_explicit_kind_and_stable_id() {
        let chromium = BrowserProfile::chromium("Profile 1".into(), "Work".into());
        assert_eq!(
            serde_json::to_value(&chromium).unwrap(),
            serde_json::json!({
                "id": "Profile 1", "kind": { "kind": "chromium_dir", "value": "Profile 1" }, "display_name": "Work"
            })
        );
        let firefox =
            BrowserProfile::firefox(PathBuf::from("/tmp/Profiles/🦊"), "Fox".into()).unwrap();
        assert_eq!(
            serde_json::to_value(&firefox).unwrap(),
            serde_json::json!({
                "id": "firefox-path:/tmp/Profiles/🦊", "kind": { "kind": "firefox_path", "value": "/tmp/Profiles/🦊" }, "display_name": "Fox"
            })
        );
        let json = serde_json::to_string(&firefox).unwrap();
        assert_eq!(
            serde_json::from_str::<BrowserProfile>(&json).unwrap(),
            firefox
        );
    }
}
