//! Platform-independent reader for Firefox-compatible profile catalogs.
//!
//! Callers supply the directory containing `profiles.ini`; locating that
//! directory for a particular browser or operating system is their job.

use crate::BrowserProfile;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq)]
pub struct FirefoxCatalog {
    /// Profiles follow `profiles.ini` section order. A group occupies its
    /// section's position, with members ordered by the database's `id`.
    pub profiles: Vec<BrowserProfile>,
    /// The ID of a listed profile, or `None` when the selected directory is
    /// absent (or no default is declared).
    pub default_profile_id: Option<String>,
    pub warnings: Vec<FirefoxCatalogWarning>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FirefoxCatalogWarning {
    pub store_id: String,
    pub reason: String,
}

#[derive(Debug)]
struct Section {
    name: String,
    values: HashMap<String, String>,
}

/// Read a catalog without changing any browser data. Only an unreadable
/// `profiles.ini` is fatal; broken group databases produce warnings and the
/// corresponding `profiles.ini` entry is used instead.
pub fn read_firefox_catalog(root: &Path, install_hash: Option<&str>) -> io::Result<FirefoxCatalog> {
    let root = root.canonicalize()?;
    let sections = parse_ini(&fs::read_to_string(root.join("profiles.ini"))?);
    let installs = fs::read_to_string(root.join("installs.ini"))
        .map(|contents| parse_ini(&contents))
        .unwrap_or_default();
    let install_default = install_hash.and_then(|hash| {
        let heading = format!("Install{hash}");
        field_in_sections(&sections, &heading, "Default")
            .or_else(|| field_in_sections(&installs, &heading, "Default"))
    });
    let legacy_default = sections
        .iter()
        .filter(|section| is_profile_section(&section.name))
        .find(|section| field(section, "Default") == Some("1"))
        .and_then(|section| field(section, "Path"));
    // A declared install default has precedence even when its directory is
    // gone: in that case no listed profile is the default.
    let selected_default = install_default
        .or(legacy_default)
        .and_then(|path| resolve_existing_dir(&root, path, None));

    let mut catalog = FirefoxCatalog::default();
    let mut seen = HashSet::new();
    for section in sections
        .iter()
        .filter(|section| is_profile_section(&section.name))
    {
        let Some(path) = field(section, "Path") else {
            continue;
        };
        if let Some(store_id) = field(section, "StoreID") {
            match read_group(&root, store_id) {
                Ok(members) => {
                    let present: Vec<_> = members
                        .into_iter()
                        .filter_map(|(path, name)| {
                            resolve_existing_dir(&root, &path, None).map(|path| (path, name))
                        })
                        .collect();
                    if !present.is_empty() {
                        for (path, name) in present {
                            append_profile(&mut catalog, &mut seen, path, name, &selected_default);
                        }
                        continue;
                    }
                    catalog.warnings.push(FirefoxCatalogWarning {
                        store_id: store_id.to_owned(),
                        reason: "group has no existing members".into(),
                    });
                }
                Err(reason) => catalog.warnings.push(FirefoxCatalogWarning {
                    store_id: store_id.to_owned(),
                    reason,
                }),
            }
        }
        let (Some(name), Some(row_path)) = (
            field(section, "Name"),
            resolve_existing_dir(&root, path, field(section, "IsRelative")),
        ) else {
            continue;
        };
        append_profile(
            &mut catalog,
            &mut seen,
            row_path,
            name.to_owned(),
            &selected_default,
        );
    }
    Ok(catalog)
}

/// Use an install default only when the catalog names exactly one install.
/// The platform adapters cannot derive Firefox's CityHash64 install identity
/// reliably from a LaunchServices bundle or a Windows registry command.
pub fn sole_firefox_install_hash(root: &Path) -> Option<String> {
    let mut hashes = HashSet::new();
    for filename in ["installs.ini", "profiles.ini"] {
        if let Ok(contents) = fs::read_to_string(root.join(filename)) {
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

fn append_profile(
    catalog: &mut FirefoxCatalog,
    seen: &mut HashSet<PathBuf>,
    path: PathBuf,
    name: String,
    selected_default: &Option<PathBuf>,
) {
    if !seen.insert(path.clone()) {
        return;
    }
    if let Ok(profile) = BrowserProfile::firefox(path.clone(), name) {
        if selected_default.as_ref() == Some(&path) {
            catalog.default_profile_id = Some(profile.id.clone());
        }
        catalog.profiles.push(profile);
    }
}

fn read_group(root: &Path, store_id: &str) -> Result<Vec<(String, String)>, String> {
    // StoreID is a filename stem, never a path supplied by the catalog.
    if store_id.is_empty() || !store_id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err("invalid StoreID".into());
    }
    let path = root
        .join("Profile Groups")
        .join(format!("{store_id}.sqlite"));
    let mut uri =
        url::Url::from_file_path(&path).map_err(|_| "cannot form SQLite file URI".to_owned())?;
    uri.query_pairs_mut()
        .append_pair("mode", "ro")
        .append_pair("immutable", "1");
    let db = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| error.to_string())?;
    let mut statement = db
        .prepare("SELECT path, name FROM Profiles ORDER BY id")
        .map_err(|error| error.to_string())?;
    let members = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|error| error.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| error.to_string())?;
    Ok(members)
}

fn parse_ini(contents: &str) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    for line in contents.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            sections.push(Section {
                name: line[1..line.len() - 1].to_owned(),
                values: HashMap::new(),
            });
        } else if let (Some(section), Some((key, value))) =
            (sections.last_mut(), line.split_once('='))
        {
            let key = key.trim();
            if !key.is_empty() {
                section
                    .values
                    .insert(key.to_owned(), value.trim().to_owned());
            }
        }
    }
    sections
}

fn is_profile_section(name: &str) -> bool {
    name.strip_prefix("Profile").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn field<'a>(section: &'a Section, key: &str) -> Option<&'a str> {
    section.values.get(key).map(String::as_str)
}

fn field_in_sections<'a>(sections: &'a [Section], heading: &str, key: &str) -> Option<&'a str> {
    sections
        .iter()
        .rev()
        .find(|section| section.name == heading)
        .and_then(|section| field(section, key))
}

fn resolve_existing_dir(root: &Path, raw: &str, is_relative: Option<&str>) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    if is_relative == Some("0") && !path.is_absolute() {
        return None;
    }
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    };
    if path.is_dir() {
        path.canonicalize().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProfileKind;
    use tempfile::TempDir;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/firefox-group")
    }

    fn names(catalog: &FirefoxCatalog) -> Vec<&str> {
        catalog
            .profiles
            .iter()
            .map(|profile| profile.display_name.as_str())
            .collect()
    }

    fn make_dir(root: &Path, path: &str) -> PathBuf {
        let path = root.join(path);
        fs::create_dir_all(&path).unwrap();
        path.canonicalize().unwrap()
    }

    fn write_ini(root: &Path, contents: &str) {
        fs::write(root.join("profiles.ini"), contents).unwrap();
    }

    fn snapshot(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        fn visit(root: &Path, current: &Path, entries: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
            for item in fs::read_dir(current).unwrap() {
                let path = item.unwrap().path();
                entries.push((
                    path.strip_prefix(root).unwrap().to_owned(),
                    if path.is_file() {
                        Some(fs::read(&path).unwrap())
                    } else {
                        None
                    },
                ));
                if path.is_dir() {
                    visit(root, &path, entries);
                }
            }
        }
        let mut entries = Vec::new();
        visit(root, root, &mut entries);
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }

    #[test]
    fn real_firefox_161_group_keeps_order_names_and_data_unchanged() {
        // Source: tests/e2e/fixtures/firefox-group in feat-profiles-e2e-harness
        // (Firefox Marionette capture; only catalog, database and times.json copied).
        let root = fixture();
        let before = snapshot(&root);
        let catalog = read_firefox_catalog(&root, None).unwrap();
        assert_eq!(names(&catalog), ["Café", "Work 🚀"]);
        assert_eq!(catalog.default_profile_id, None);
        assert!(catalog.warnings.is_empty());
        for (profile, leaf) in catalog
            .profiles
            .iter()
            .zip(["y58ghk0v.GroupSeed", "M7DqJksF.Profile 1"])
        {
            let expected = root.join(leaf).canonicalize().unwrap();
            assert_eq!(profile.kind, ProfileKind::FirefoxPath(expected.clone()));
            assert_eq!(profile.id, format!("firefox-path:{}", expected.display()));
        }
        // Compares every fixture file's bytes and every directory entry,
        // including the absence of SQLite -wal and -shm sidecars.
        assert_eq!(snapshot(&root), before);
    }

    #[test]
    fn relative_backslash_and_absolute_paths_use_ini_order_and_install_default() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("catalog");
        fs::create_dir(&root).unwrap();
        let first = make_dir(&root, "Profiles/first");
        let second = make_dir(&root, "Profiles/second");
        let absolute = make_dir(temp.path(), "external/third");
        write_ini(
            &root,
            &format!(
                "[General]\nVersion=2\n[BackgroundTasksProfiles]\nPath=ignored\n\
                 [Profile8]\nName=First\nIsRelative=1\nPath=Profiles/first\nDefault=1\n\
                 [Profile3]\nName=Second\nIsRelative=1\nPath=Profiles\\second\n\
                 [Profile10]\nName=Third\nIsRelative=0\nPath={}\n\
                 [InstallABC]\nDefault=Profiles\\second\n",
                absolute.display()
            ),
        );
        let catalog = read_firefox_catalog(&root, Some("ABC")).unwrap();
        assert_eq!(names(&catalog), ["First", "Second", "Third"]);
        assert_eq!(
            catalog.default_profile_id,
            Some(format!("firefox-path:{}", second.display()))
        );
        assert_eq!(
            catalog
                .profiles
                .iter()
                .map(|profile| profile.kind.clone())
                .collect::<Vec<_>>(),
            [first.clone(), second.clone(), absolute].map(ProfileKind::FirefoxPath)
        );
        assert_eq!(
            read_firefox_catalog(&root, None)
                .unwrap()
                .default_profile_id,
            Some(format!("firefox-path:{}", first.display()))
        );
    }

    #[test]
    fn installs_ini_backs_up_install_hash_and_missing_default_stays_none() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        let first = make_dir(root, "first");
        let second = make_dir(root, "second");
        write_ini(
            root,
            "[Profile0]\nName=First\nPath=first\nDefault=1\n\
             [Profile1]\nName=Second\nPath=second\n",
        );
        fs::write(root.join("installs.ini"), "[InstallABC]\nDefault=second\n").unwrap();
        assert_eq!(
            read_firefox_catalog(root, Some("ABC"))
                .unwrap()
                .default_profile_id,
            Some(format!("firefox-path:{}", second.display()))
        );
        assert_eq!(
            read_firefox_catalog(root, Some("UNKNOWN"))
                .unwrap()
                .default_profile_id,
            Some(format!("firefox-path:{}", first.display()))
        );
        fs::write(root.join("installs.ini"), "[InstallABC]\nDefault=gone\n").unwrap();
        assert_eq!(
            read_firefox_catalog(root, Some("ABC"))
                .unwrap()
                .default_profile_id,
            None
        );
    }

    #[test]
    fn bom_crlf_duplicate_keys_garbage_missing_fields_and_unicode() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        let unicode = make_dir(root, "プロファイル 🦊");
        write_ini(
            root,
            "\u{feff}garbage\r\n[General]\r\nVersion=2\r\n\
             [Profile0]\r\nName=Old\r\nName=仕事 🚀\r\nPath=wrong\r\n\
             broken line\r\nPath=プロファイル 🦊\r\nDefault=1\r\n\
             [Profile1]\r\nName=Missing path\r\n\
             [Profile2]\r\nPath=プロファイル 🦊\r\n\
             [NotProfile3]\r\nName=Ignored\r\nPath=プロファイル 🦊\r\n",
        );
        let catalog = read_firefox_catalog(root, None).unwrap();
        assert_eq!(names(&catalog), ["仕事 🚀"]);
        assert_eq!(
            catalog.default_profile_id,
            Some(format!("firefox-path:{}", unicode.display()))
        );
    }

    #[test]
    fn missing_profile_directory_is_skipped_with_no_phantom_default() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        make_dir(root, "exists");
        write_ini(
            root,
            "[Profile0]\nName=Absent\nPath=missing\nDefault=1\n\
             [Profile1]\nName=Present\nPath=exists\n",
        );
        let catalog = read_firefox_catalog(root, None).unwrap();
        assert_eq!(names(&catalog), ["Present"]);
        assert_eq!(catalog.default_profile_id, None);
    }

    #[test]
    fn missing_corrupt_and_unknown_group_databases_fall_back_without_hiding_other_rows() {
        for failure in ["missing", "corrupt", "schema"] {
            let temp = TempDir::new().unwrap();
            let root = temp.path();
            make_dir(root, "group");
            make_dir(root, "other");
            fs::create_dir(root.join("Profile Groups")).unwrap();
            write_ini(
                root,
                "[Profile0]\nName=Group fallback\nPath=group\nStoreID=abc123\n\
                 [Profile1]\nName=Other\nPath=other\n",
            );
            let db_path = root.join("Profile Groups/abc123.sqlite");
            match failure {
                "corrupt" => fs::write(&db_path, b"not a database").unwrap(),
                "schema" => {
                    let db = Connection::open(&db_path).unwrap();
                    db.execute("CREATE TABLE Profiles (unexpected TEXT)", [])
                        .unwrap();
                }
                _ => (),
            }
            let catalog = read_firefox_catalog(root, None).unwrap();
            assert_eq!(names(&catalog), ["Group fallback", "Other"], "{failure}");
            assert_eq!(catalog.warnings.len(), 1, "{failure}");
            assert_eq!(catalog.warnings[0].store_id, "abc123");
            assert!(!catalog.warnings[0].reason.is_empty());
        }
    }

    #[test]
    fn group_members_survive_a_missing_recently_used_row_and_duplicate_paths() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        make_dir(root, "member");
        fs::create_dir(root.join("Profile Groups")).unwrap();
        let db = Connection::open(root.join("Profile Groups/abc123.sqlite")).unwrap();
        db.execute(
            "CREATE TABLE Profiles (id INTEGER, path TEXT, name TEXT, extra TEXT)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO Profiles VALUES (1, 'member', 'Member 🦊', 'ignored')",
            [],
        )
        .unwrap();
        drop(db);
        write_ini(
            root,
            "[Profile0]\nName=Recent\nPath=missing\nStoreID=abc123\n\
             [Profile1]\nName=Duplicate\nPath=member\n",
        );
        let catalog = read_firefox_catalog(root, None).unwrap();
        assert_eq!(names(&catalog), ["Member 🦊"]);
        assert!(catalog.warnings.is_empty());
    }

    #[test]
    fn group_row_default_selects_its_recent_member_without_listing_row_twice() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        make_dir(root, "first");
        let recent = make_dir(root, "recent");
        fs::create_dir(root.join("Profile Groups")).unwrap();
        let db = Connection::open(root.join("Profile Groups/abc123.sqlite")).unwrap();
        db.execute(
            "CREATE TABLE Profiles (id INTEGER, path TEXT, name TEXT)",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO Profiles VALUES (2, 'recent', 'Recent 🚀')", [])
            .unwrap();
        db.execute("INSERT INTO Profiles VALUES (1, 'first', 'First')", [])
            .unwrap();
        drop(db);
        write_ini(
            root,
            "[Profile0]\nName=Group row\nPath=recent\nStoreID=abc123\nDefault=1\n",
        );
        let catalog = read_firefox_catalog(root, None).unwrap();
        assert_eq!(names(&catalog), ["First", "Recent 🚀"]);
        assert_eq!(
            catalog.default_profile_id,
            Some(format!("firefox-path:{}", recent.display()))
        );
    }

    #[test]
    fn sole_install_hash_is_used_only_when_unambiguous() {
        let temp = TempDir::new().unwrap();
        let root = temp.path();
        make_dir(root, "Profiles/work");
        make_dir(root, "Profiles/personal");
        write_ini(root, "[Profile0]\nName=Personal\nPath=Profiles/personal\nDefault=1\n[Profile1]\nName=Work\nPath=Profiles/work\n");
        fs::write(
            root.join("installs.ini"),
            "[InstallABC123]\nDefault=Profiles/work\n",
        )
        .unwrap();
        let hash = sole_firefox_install_hash(root);
        assert_eq!(hash.as_deref(), Some("ABC123"));
        assert_eq!(
            read_firefox_catalog(root, hash.as_deref())
                .unwrap()
                .default_profile_id,
            Some(format!(
                "firefox-path:{}",
                root.join("Profiles/work").display()
            ))
        );
        fs::write(
            root.join("installs.ini"),
            "[InstallABC123]\nDefault=Profiles/work\n[InstallDEF456]\nDefault=Profiles/personal\n",
        )
        .unwrap();
        assert_eq!(sole_firefox_install_hash(root), None);
        assert_eq!(
            read_firefox_catalog(root, None).unwrap().default_profile_id,
            Some(format!(
                "firefox-path:{}",
                root.join("Profiles/personal").display()
            ))
        );
    }
}
