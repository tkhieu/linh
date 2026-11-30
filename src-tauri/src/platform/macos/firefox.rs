//! Firefox-family catalogs and profile-lock liveness on macOS.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use linh_core::{
    read_firefox_catalog, sole_firefox_install_hash, Browser, BrowserFamily, BrowserProfile,
    ProfileKind, Target,
};

// Darwin's fcntl(2) flock layout and constants, scoped here because this
// platform module is the only macOS user and needs no new dependency.
mod darwin {
    #[cfg(test)]
    use std::ffi::c_void;
    use std::ffi::{c_int, c_short};

    pub const F_GETLK: c_int = 7;
    #[cfg(test)]
    pub const F_SETLK: c_int = 8;
    pub const F_WRLCK: c_short = 3;
    pub const F_UNLCK: c_short = 2;
    #[cfg(test)]
    pub const SIGTERM: c_int = 15;

    #[repr(C)]
    pub struct Flock {
        pub start: i64,
        pub len: i64,
        pub pid: c_int,
        pub kind: c_short,
        pub whence: c_short,
    }

    unsafe extern "C" {
        pub fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        #[cfg(test)]
        pub fn pipe(fds: *mut c_int) -> c_int;
        #[cfg(test)]
        pub fn fork() -> c_int;
        #[cfg(test)]
        pub fn close(fd: c_int) -> c_int;
        #[cfg(test)]
        pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        #[cfg(test)]
        pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        #[cfg(test)]
        pub fn pause() -> c_int;
        #[cfg(test)]
        pub fn kill(pid: c_int, signal: c_int) -> c_int;
        #[cfg(test)]
        pub fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
        #[cfg(test)]
        pub fn _exit(status: c_int) -> !;
    }
}

fn catalog_roots(bundle_id: &str, home: &Path) -> Vec<PathBuf> {
    let support = home.join("Library/Application Support");
    let names: &[&str] = match bundle_id {
        "org.mozilla.firefox" | "org.mozilla.firefoxdeveloperedition" | "org.mozilla.nightly" => {
            &["Firefox"]
        }
        // Current installers declare Profile=librewolf / Profile=zen in
        // application.ini. Older catalog references and cask cleanup paths
        // also use title case; retain that fallback for case-sensitive disks.
        "net.librewolf.librewolf" => &["librewolf", "LibreWolf"],
        "app.zen-browser.zen" => &["zen", "Zen"],
        _ => &[],
    };
    names.iter().map(|name| support.join(name)).collect()
}

pub fn profiles_for(bundle_id: &str) -> Vec<BrowserProfile> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    profiles_for_at(bundle_id, &home)
}

fn profiles_for_at(bundle_id: &str, home: &Path) -> Vec<BrowserProfile> {
    for root in catalog_roots(bundle_id, home) {
        if !root.join("profiles.ini").is_file() {
            continue;
        }
        let hash = sole_firefox_install_hash(&root);
        if let Ok(catalog) = read_firefox_catalog(&root, hash.as_deref()) {
            return catalog.profiles;
        }
    }
    Vec::new()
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
    let Ok(file) = File::open(path.join(".parentlock")) else {
        return false;
    };
    let mut lock = darwin::Flock {
        kind: darwin::F_WRLCK,
        whence: 0,
        start: 0,
        len: 0,
        pid: 0,
    };
    // F_GETLK only queries the conflicting owner; it never takes a lock.
    let queried = unsafe { darwin::fcntl(file.as_raw_fd(), darwin::F_GETLK, &mut lock) == 0 };
    queried && lock.kind != darwin::F_UNLCK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "linh-mac-firefox-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn roots_and_catalogs_for_verified_bundles() {
        let temp = fixture_root("catalog");
        for (id, name) in [
            ("org.mozilla.firefox", "Firefox"),
            ("org.mozilla.firefoxdeveloperedition", "Firefox"),
            ("org.mozilla.nightly", "Firefox"),
            ("net.librewolf.librewolf", "librewolf"),
            ("app.zen-browser.zen", "zen"),
        ] {
            let root = temp.join("Library/Application Support").join(name);
            fs::create_dir_all(root.join("Profiles/work")).unwrap();
            fs::write(
                root.join("profiles.ini"),
                "[Profile0]\nName=Work\nIsRelative=1\nPath=Profiles/work\nDefault=1\n",
            )
            .unwrap();
            assert!(catalog_roots(id, &temp).contains(&root));
            assert_eq!(profiles_for_at(id, &temp)[0].display_name, "Work");
        }
        assert!(catalog_roots("com.apple.safari", &temp).is_empty());
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn stale_parentlock_is_not_running_but_another_process_lock_is() {
        let temp = fixture_root("lock");
        let path = temp.join(".parentlock");
        fs::write(&path, "").unwrap();
        assert!(!profile_running(&temp));
        let file = File::options().read(true).write(true).open(&path).unwrap();
        let mut pipes = [0; 2];
        assert_eq!(unsafe { darwin::pipe(pipes.as_mut_ptr()) }, 0);
        let child = unsafe { darwin::fork() };
        assert!(child >= 0);
        if child == 0 {
            unsafe {
                darwin::close(pipes[0]);
                let mut lock = darwin::Flock {
                    kind: darwin::F_WRLCK,
                    whence: 0,
                    start: 0,
                    len: 0,
                    pid: 0,
                };
                let ready =
                    u8::from(darwin::fcntl(file.as_raw_fd(), darwin::F_SETLK, &mut lock) == 0);
                darwin::write(pipes[1], (&ready as *const u8).cast(), 1);
                darwin::pause();
                darwin::_exit(0);
            }
        }
        unsafe {
            darwin::close(pipes[1]);
        }
        let mut ready = 0_u8;
        let received = unsafe { darwin::read(pipes[0], (&mut ready as *mut u8).cast(), 1) };
        let live = profile_running(&temp);
        unsafe {
            darwin::kill(child, darwin::SIGTERM);
            darwin::waitpid(child, std::ptr::null_mut(), 0);
            darwin::close(pipes[0]);
        }
        assert_eq!((received, ready), (1, 1));
        assert!(live);
        assert!(!profile_running(&temp));
        fs::remove_dir_all(temp).unwrap();
    }
}
