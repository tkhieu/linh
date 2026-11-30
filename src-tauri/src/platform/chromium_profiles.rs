//! Shared Chromium `Local State` profile reader. Each OS supplies its own root.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use linh_core::BrowserProfile;
use serde_json::Value;

pub fn read_profiles(path: &Path) -> Vec<BrowserProfile> {
    let Ok(data) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(&data) else {
        return Vec::new();
    };
    parse_profiles(&json)
}

fn field<'a>(info: &'a Value, key: &str) -> &'a str {
    info.get(key).and_then(Value::as_str).unwrap_or("")
}

fn gaia_name(info: &Value) -> &str {
    let given = field(info, "gaia_given_name");
    if given.is_empty() {
        field(info, "gaia_name")
    } else {
        given
    }
}

fn display_name(dir: &str, info: &Value, entries: &BTreeMap<String, &Value>) -> String {
    // Chromium's ProfileAttributesEntry::GetName/ShouldShowProfileLocalName:
    // https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/browser/profiles/profile_attributes_entry.cc
    let local = info.get("name").and_then(Value::as_str).unwrap_or(dir);
    let gaia = gaia_name(info);
    if gaia.is_empty() {
        return local.to_string();
    }
    if gaia.eq_ignore_ascii_case(local) {
        return gaia.to_string();
    }
    let default_name = info
        .get("is_using_default_name")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let show_local = !default_name
        || entries.iter().any(|(other_dir, other)| {
            other_dir != dir
                && gaia_name(other) == gaia
                && (gaia.eq_ignore_ascii_case(
                    other
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(other_dir),
                ) || other
                    .get("is_using_default_name")
                    .and_then(Value::as_bool)
                    .unwrap_or(false))
        });
    if show_local {
        format!("{gaia} ({local})")
    } else {
        gaia.to_string()
    }
}

fn parse_profiles(json: &Value) -> Vec<BrowserProfile> {
    let Some(profile) = json.get("profile") else {
        return Vec::new();
    };
    let Some(cache) = profile.get("info_cache").and_then(Value::as_object) else {
        return Vec::new();
    };
    let entries: BTreeMap<String, &Value> = cache
        .iter()
        .filter(|(_, info)| info.get("is_ephemeral").and_then(Value::as_bool) != Some(true))
        .map(|(dir, info)| (dir.clone(), info))
        .collect();
    let mut order: Vec<&str> = profile
        .get("profiles_order")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    order.extend(entries.keys().map(String::as_str));
    let mut remaining = entries.clone();
    order
        .into_iter()
        .filter_map(|dir| {
            let info = remaining.remove(dir)?;
            Some(BrowserProfile::chromium(
                dir.to_string(),
                display_name(dir, info, &entries),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_names_and_filters_ephemeral_profiles() {
        let state = serde_json::json!({"profile": {
            "profiles_order": ["Profile 2", "Default", "missing", "Profile 2"],
            "info_cache": {
                "Default": {"name":"Person 1", "gaia_given_name":"Alex", "is_using_default_name":true},
                "Profile 1": {"name":"Work", "gaia_name":"Alex Smith", "is_using_default_name":false},
                "Profile 2": {"name":"Person 2", "gaia_given_name":"Alex", "is_using_default_name":true},
                "Profile 3": {"name":"Hidden", "is_ephemeral":true},
                "Profile 4": {"name":"Alex", "gaia_name":"Alex", "is_using_default_name":false},
                "Profile 5": {"name":"Person 5", "gaia_given_name":"Jordan", "is_using_default_name":true}
            }
        }});
        let profiles = parse_profiles(&state);
        assert_eq!(
            profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            [
                "Profile 2",
                "Default",
                "Profile 1",
                "Profile 4",
                "Profile 5"
            ]
        );
        assert_eq!(
            profiles
                .iter()
                .map(|p| p.display_name.as_str())
                .collect::<Vec<_>>(),
            [
                "Alex (Person 2)",
                "Alex (Person 1)",
                "Alex Smith (Work)",
                "Alex",
                "Jordan"
            ]
        );
    }
}
