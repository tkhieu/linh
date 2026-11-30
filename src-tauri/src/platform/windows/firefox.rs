//! Firefox-family catalogs and profile-lock liveness on Windows.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use linh_core::{
    read_firefox_catalog, sole_firefox_install_hash, Browser, BrowserFamily, BrowserProfile,
    ProfileKind, Target,
};

use super::dirs::Dirs;

pub(crate) fn is_zen_identity(identity: &str) -> bool {
    let identity = identity.to_ascii_lowercase();
    identity.contains("zenbrowser")
        || identity
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|token| token == "zen")
}

fn catalog_root(identity: &str, dirs: &Dirs) -> Option<PathBuf> {
    let roaming = dirs.config_home.parent()?;
    let identity = identity.to_ascii_lowercase();
    let subdir = if identity.contains("librewolf") {
        "librewolf"
    } else if is_zen_identity(&identity) {
        "zen"
    } else if identity.contains("firefox") {
        "Mozilla/Firefox"
    } else {
        return None;
    };
    Some(roaming.join(subdir))
}

pub fn profiles_for(identity: &str, dirs: &Dirs) -> Vec<BrowserProfile> {
    let Some(root) = catalog_root(identity, dirs) else {
        return Vec::new();
    };
    if !root.join("profiles.ini").is_file() {
        return Vec::new();
    }
    let hash = sole_firefox_install_hash(&root);
    read_firefox_catalog(&root, hash.as_deref())
        .map(|catalog| catalog.profiles)
        .unwrap_or_default()
}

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
    let lock = path.join("parent.lock");
    if !lock.is_file() {
        return false;
    }
    // Firefox keeps this file open without sharing while a profile runs.
    // Query it read-only with exclusive sharing; a stale file opens normally.
    match OpenOptions::new().read(true).share_mode(0).open(lock) {
        Ok(_file) => false,
        Err(error) => matches!(error.raw_os_error(), Some(32 | 33)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture_dirs(root: &Path) -> Dirs {
        Dirs {
            config_home: root.join("Roaming/Linh"),
            state_home: root.join("Local/Linh"),
        }
    }

    #[test]
    fn roots_and_catalogs_for_firefox_family() {
        let root =
            std::env::temp_dir().join(format!("linh-win-firefox-catalog-{}", std::process::id()));
        let dirs = fixture_dirs(&root);
        for (id, subdir) in [
            ("Mozilla Firefox", "Mozilla/Firefox"),
            ("Firefox Developer Edition", "Mozilla/Firefox"),
            ("Firefox Nightly", "Mozilla/Firefox"),
            ("Firefox ESR", "Mozilla/Firefox"),
            ("LibreWolf", "librewolf"),
            ("Zen Browser", "zen"),
        ] {
            let catalog = root.join("Roaming").join(subdir);
            fs::create_dir_all(catalog.join("Profiles/work")).unwrap();
            fs::write(
                catalog.join("profiles.ini"),
                "[Profile0]\nName=Work\nIsRelative=1\nPath=Profiles/work\nDefault=1\n",
            )
            .unwrap();
            assert_eq!(catalog_root(id, &dirs), Some(catalog));
            assert_eq!(profiles_for(id, &dirs)[0].display_name, "Work");
        }
        assert_eq!(catalog_root("Waterfox", &dirs), None);
        assert_eq!(catalog_root("Citizen Browser", &dirs), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn live_and_stale_parent_lock_are_distinguished() {
        let root =
            std::env::temp_dir().join(format!("linh-win-firefox-lock-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        assert!(!profile_running(&root));
        let path = root.join("parent.lock");
        fs::write(&path, "").unwrap();
        assert!(!profile_running(&root));
        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(profile_running(&root));
        drop(held);
        assert!(!profile_running(&root));
        fs::remove_dir_all(root).unwrap();
    }
}
