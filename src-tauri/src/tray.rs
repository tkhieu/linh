use linh_core::{Browser, BrowserFamily, PlatformCaps, Target};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, Submenu};
use tauri::{AppHandle, Wry};

use crate::state::AppState;

pub const TRAY_ID: &str = "main";

#[derive(Debug, PartialEq)]
struct Entry {
    label: String,
    target: Target,
}

fn primary_entries(state: &AppState) -> Vec<Entry> {
    let browsers = state.browsers.lock().unwrap();
    primary_entries_for(&browsers, state.caps)
}

/// Pure so it's unit-tested directly: `restrict_profile_private` (Mac
/// App Store build) must never offer a profile or private-window menu
/// entry here, the same way `ui/src/targets.ts::deriveTargets` hides
/// them from the Settings picker — a tray entry is itself a way to set
/// `Config::primary`, so an entry this platform can't actually launch
/// would otherwise let the tray persist one anyway (`handle_primary_pick`
/// in `main.rs`).
fn primary_entries_for(browsers: &[Browser], caps: PlatformCaps) -> Vec<Entry> {
    let mut entries = Vec::new();
    for browser in browsers.iter() {
        entries.push(Entry {
            label: browser.display_name.clone(),
            target: Target {
                browser: browser.id.clone(),
                profile: None,
                private: false,
            },
        });
        if caps.restrict_profile_private {
            continue;
        }
        for profile in browser.profiles.iter().filter(|_| {
            matches!(
                browser.family,
                BrowserFamily::Chromium | BrowserFamily::Firefox
            )
        }) {
            entries.push(Entry {
                label: format!("{} — {}", browser.display_name, profile.display_name),
                target: Target {
                    browser: browser.id.clone(),
                    profile: Some(profile.id.clone()),
                    private: false,
                },
            });
        }
        if browser.supports_private {
            entries.push(Entry {
                label: format!("{} (Private)", browser.display_name),
                target: Target {
                    browser: browser.id.clone(),
                    profile: None,
                    private: true,
                },
            });
        }
    }
    entries
}

/// Builds the tray menu ("Primary Browser" submenu, "Settings…", "Quit")
/// once, and stores the built `CheckMenuItem`s (and the `Target` each one
/// corresponds to, by the same index) in `state` so that:
/// - the click handler can map a `primary:<index>` menu id back to a
///   `Target`;
/// - [`sync_checked_state`] can later update which item is checked
///   in place, without replacing the menu object (tauri's tray menu
///   cannot be swapped out on Linux once set, only mutated).
pub fn build_initial(app: &AppHandle<Wry>, state: &AppState) -> tauri::Result<Menu<Wry>> {
    let entries = primary_entries(state);
    let current_primary = state.config.lock().unwrap().primary.clone();

    let mut items: Vec<CheckMenuItem<Wry>> = Vec::with_capacity(entries.len());
    let mut targets: Vec<Target> = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.into_iter().enumerate() {
        let checked = entry.target == current_primary;
        let item = CheckMenuItem::with_id(
            app,
            format!("primary:{idx}"),
            &entry.label,
            true,
            checked,
            None::<&str>,
        )?;
        items.push(item);
        targets.push(entry.target);
    }

    let item_refs: Vec<&dyn IsMenuItem<Wry>> =
        items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let primary_submenu = Submenu::with_items(app, "Primary Browser", true, &item_refs)?;

    let settings_item = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&primary_submenu, &settings_item, &quit_item])?;

    *state.primary_targets.lock().unwrap() = targets;
    *state.primary_items.lock().unwrap() = items;

    Ok(menu)
}

/// Re-checks the tray's "Primary Browser" items in place to match the
/// current config, e.g. after a tray click or `save_config`.
pub fn sync_checked_state(state: &AppState) {
    let current_primary = state.config.lock().unwrap().primary.clone();
    let targets = state.primary_targets.lock().unwrap();
    let items = state.primary_items.lock().unwrap();
    for (target, item) in targets.iter().zip(items.iter()) {
        let _ = item.set_checked(*target == current_primary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use linh_core::{BrowserFamily, BrowserProfile, InstallKind};

    fn unrestricted() -> PlatformCaps {
        PlatformCaps {
            source_app_rules: false,
            restrict_profile_private: false,
        }
    }

    fn restricted() -> PlatformCaps {
        PlatformCaps {
            source_app_rules: false,
            restrict_profile_private: true,
        }
    }

    fn chrome() -> Browser {
        Browser {
            id: "chrome".to_string(),
            display_name: "Google Chrome".to_string(),
            family: BrowserFamily::Chromium,
            install: InstallKind::Native {
                exec: "/Applications/Google Chrome.app".to_string(),
            },
            profiles: vec![BrowserProfile::chromium(
                "Profile 1".to_string(),
                "Work".to_string(),
            )],
            supports_private: true,
            icon: None,
            desktop_file: None,
        }
    }

    #[test]
    fn unrestricted_lists_the_plain_profile_and_private_entries() {
        let entries = primary_entries_for(&[chrome()], unrestricted());
        assert_eq!(
            entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            vec![
                "Google Chrome",
                "Google Chrome — Work",
                "Google Chrome (Private)"
            ]
        );
    }

    #[test]
    fn firefox_profiles_are_listed() {
        let mut firefox = chrome();
        firefox.id = "firefox".into();
        firefox.display_name = "Firefox".into();
        firefox.family = BrowserFamily::Firefox;
        firefox.profiles =
            vec![BrowserProfile::firefox("/tmp/Profiles/🦊".into(), "Fox".into()).unwrap()];
        let entries = primary_entries_for(&[firefox], unrestricted());
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.label.as_str())
                .collect::<Vec<_>>(),
            ["Firefox", "Firefox — Fox", "Firefox (Private)"]
        );
        assert_eq!(
            entries[1].target.profile.as_deref(),
            Some("firefox-path:/tmp/Profiles/🦊")
        );
    }

    #[test]
    fn restricted_platform_only_lists_the_plain_entry() {
        let entries = primary_entries_for(&[chrome()], restricted());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "Google Chrome");
        assert_eq!(
            entries[0].target,
            Target {
                browser: "chrome".to_string(),
                profile: None,
                private: false,
            }
        );
    }
}
