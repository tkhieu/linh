#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod allocator;
mod commands;
mod mem_profile;
mod platform;
mod prompt_state;
mod routing;
mod settings_window;
mod state;
mod tray;
mod updates;
mod webkit_tune;

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use tauri::image::Image;
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

/// Tray icon per platform: macOS reads the black symbolic mark as a
/// template image (the OS tints it for light/dark menu bars), Linux/GNOME
/// panels are dark so the white symbolic mark stays legible, and Windows
/// has no template-image convention so it keeps the full-colour mark.
#[cfg(target_os = "macos")]
const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray/macos.png");
#[cfg(target_os = "linux")]
const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray/linux.png");
#[cfg(target_os = "windows")]
const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray/windows.png");

use platform::url_intake;
use state::AppState;

/// Registry for launches (argv + the moment each was received) that race
/// in via the single-instance callback before `setup` has `app.manage`d
/// `AppState` yet. `Some(queue)` means "not ready": any launch must be
/// queued rather than routed, since `AppState` may not be managed. `None`
/// means "ready": `app.manage` has already run, so a launch can be
/// routed directly via `try_state` without risking a panic.
///
/// The check ("are we ready?") and the enqueue must happen as one atomic
/// step under the lock — checking `try_state()` and *then* enqueuing
/// (two separate lock-free steps) leaves a window where `setup` marks
/// the registry ready and drains it in between, permanently losing the
/// URL. [`enqueue_if_pending`] and [`mark_ready`] below only ever run
/// while holding `PENDING_LAUNCHES`'s lock, closing that window.
static PENDING_LAUNCHES: Mutex<PendingRegistry> = Mutex::new(Some(Vec::new()));

/// `None` once `setup` has `app.manage`d `AppState`; until then,
/// `Some(queue)` of each queued launch's argv and receive timestamp.
type PendingRegistry = Option<Vec<(Instant, Vec<String>)>>;

/// If `registry` is still pending, queues `(received_at, args)` and
/// returns `None`. If `registry` is already marked ready, hands `args`
/// back unchanged so the caller can route it directly instead of queuing
/// something that will now never be drained.
fn enqueue_if_pending(
    registry: &mut PendingRegistry,
    received_at: Instant,
    args: Vec<String>,
) -> Option<Vec<String>> {
    match registry {
        Some(queue) => {
            queue.push((received_at, args));
            None
        }
        None => Some(args),
    }
}

/// Takes the queued launches out of `registry` for dispatching, leaving
/// it `Some(vec![])` — still *not* ready. Call [`mark_ready`] only after
/// every launch this returns has actually been dispatched, without ever
/// releasing the registry's lock in between: a newer single-instance
/// callback needs that same lock to enqueue or to check readiness, so
/// holding it across the dispatch loop makes that callback wait until
/// every older queued URL has been dispatched first — preserving
/// arrival order, so the most recently dispatched one is left as the
/// prompt's pending URL ("latest wins").
fn drain_pending(registry: &mut PendingRegistry) -> Vec<(Instant, Vec<String>)> {
    registry.as_mut().map(std::mem::take).unwrap_or_default()
}

/// Marks `registry` ready (`None`). Idempotent.
fn mark_ready(registry: &mut PendingRegistry) {
    *registry = None;
}

/// A macOS Apple Event can batch several URLs into one `Opened` event
/// (e.g. the user selects several links and chooses "Open" at once, or
/// several apps request an open in quick succession); an argv-based
/// launch on Linux/Windows only ever carries one URL per process launch,
/// so [`dispatch_launch`] looking at only the first argument is intentional.
/// This passes each event URL through intake, including rejected URLs so
/// they can produce a notification. For each — one per `enqueue_if_pending`
/// call, in order — either enqueues it or returns it for immediate
/// dispatch, so a batch of N links behaves like N separate single-URL
/// launches rather than only the first one.
#[cfg(target_os = "macos")]
fn routable_launches_to_dispatch(
    registry: &mut PendingRegistry,
    received_at: Instant,
    urls: &[url::Url],
) -> Vec<Vec<String>> {
    urls.iter()
        .filter_map(|url| {
            enqueue_if_pending(registry, received_at, vec!["linh".into(), url.to_string()])
        })
        .collect()
}

/// Routes `args`' first browser-viewable document or web URL (logged, timed
/// from `received_at`), or shows the settings window if there is none —
/// creating it on demand (see [`settings_window::show_or_create`]) the
/// first time it's needed. Only ever looks at the first routable URL in
/// `args`, which is correct for every caller: argv (Linux/Windows) only
/// ever carries one per launch, and macOS's own listener (see `setup`
/// below) already splits a batched Apple Event into one single-URL call
/// per URL before calling this.
fn dispatch_launch(app: &AppHandle, state: &AppState, args: &[String], received_at: Instant) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new("/").to_path_buf());
    match url_intake::select_launch(args, &cwd) {
        url_intake::LaunchInput::Route(url) => routing::route_url(app, state, &url, received_at),
        url_intake::LaunchInput::Settings => settings_window::show_or_create(app, &state.dirs),
        url_intake::LaunchInput::Rejected(reason) => {
            platform::logging::log_line(
                &state.dirs,
                &format!("rejected launch argument: {reason}"),
            );
            platform::current::notify::notify_error(
                &state.dirs,
                "Linh: file not opened",
                "This file cannot be opened in a browser.",
            );
        }
    }
}

#[cfg(test)]
mod local_launch_regression {
    use super::*;

    #[test]
    fn html_document_reaches_dispatch_selection() {
        let path =
            std::env::temp_dir().join(format!("linh-local-launch-{}.html", std::process::id()));
        std::fs::write(&path, "<!doctype html>").unwrap();
        let args = vec!["linh".to_string(), path.to_string_lossy().into_owned()];
        let selected = url_intake::select_launch(&args, Path::new("/"));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            selected,
            url_intake::LaunchInput::Route(url::Url::from_file_path(path).unwrap().to_string())
        );
    }
}

fn main() {
    // The e2e harness uses the same platform discovery and launch-command
    // paths as AppState, without starting a webview. Release builds omit it.
    #[cfg(debug_assertions)]
    if std::env::var_os("LINH_E2E_DUMP_PROFILES").is_some() {
        let dirs = platform::current::dirs::Dirs::from_env();
        #[cfg(target_os = "linux")]
        let found = platform::linux::browsers::detect_browsers_and_aliases(&dirs).browsers;
        #[cfg(not(target_os = "linux"))]
        let found = platform::current::browsers::detect_browsers(&dirs);
        println!("{}", serde_json::to_string(&found).unwrap());
        return;
    }

    // Probe the actual running-profile decision on hosted desktop runners.
    // The command contains only argv; the harness still launches a real URL
    // separately and checks the receiving browser's history.
    #[cfg(all(debug_assertions, any(target_os = "macos", target_os = "windows")))]
    if let Some(raw) = std::env::var_os("LINH_E2E_PROBE_COMMAND") {
        let target: linh_core::Target =
            serde_json::from_str(&raw.to_string_lossy()).expect("valid e2e target");
        let dirs = platform::current::dirs::Dirs::from_env();
        let browser = platform::current::browsers::detect_browsers(&dirs)
            .into_iter()
            .find(|browser| browser.id == target.browser)
            .expect("e2e browser discovered");
        let command = platform::launcher::build_launch_command(
            &browser,
            &target,
            "http://127.0.0.1:8765/e2e-probe",
        )
        .expect("e2e launch command");
        println!(
            "{}",
            serde_json::json!({"program": command.program, "args": command.args})
        );
        return;
    }

    allocator::cap_arenas();
    // Must run before the builder below builds its first window (and so
    // its first `WebContext`/`WebsiteDataManager`) — see webkit_tune's
    // doc comment for why this can't instead happen from `setup`.
    webkit_tune::configure_before_tauri();
    // Captured before anything else so first-launch latency logging
    // honestly includes browser scanning and config load, not just the
    // final routing decision.
    let process_start = Instant::now();

    #[allow(unused_mut)] // only mutated under `#[cfg(feature = "self-update")]` below
    let mut builder = tauri::Builder::default()
        .on_page_load(move |webview, payload| {
            if let Some(state) = webview.try_state::<AppState>() {
                mem_profile::log_window_ready_if_relevant(
                    &state.dirs,
                    process_start,
                    webview.label(),
                    payload.event(),
                );
            }
        })
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            // The moment this already-running instance was actually
            // notified of the second launch's argv.
            let received_at = Instant::now();
            let not_queued = {
                let mut registry = PENDING_LAUNCHES.lock().unwrap();
                enqueue_if_pending(
                    &mut registry,
                    received_at,
                    url_intake::normalize_process_args(args, Path::new(&cwd)),
                )
            };
            // `not_queued` is `Some(args)` only when the registry was
            // already marked ready, which `setup` only does *after*
            // `app.manage(AppState)` — so `try_state` is guaranteed to
            // succeed here; the `if let` is defensive, not a silent drop.
            if let Some(args) = not_queued {
                if let Some(state) = app.try_state::<AppState>() {
                    dispatch_launch(app, &state, &args, received_at);
                }
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init());
    // Store policy forbids a self-updating code path at all (see the
    // `self-update` feature's doc comment in Cargo.toml), so this flavour
    // of Linh never even registers the plugin, let alone calls it.
    #[cfg(feature = "self-update")]
    {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
        .setup(move |app| {
            // Must run before `AppState::init()` (next line): on the Mac
            // App Store build, that call's own `notify::notify_error`
            // (config-broken path) is the earliest notification in the
            // process, and needs this handle already stashed to reach a
            // real toast instead of only logging — see
            // `platform::macos::notify`'s doc comment.
            #[cfg(target_os = "macos")]
            crate::platform::macos::notify::set_app_handle(app.handle().clone());
            let state = AppState::init();
            app.manage(state);
            let app_handle = app.handle().clone();
            let state_handle = app.state::<AppState>();

            // macOS delivers an http(s) link as an Apple Event
            // (`kAEGetURL`), not argv: Tauri surfaces it as
            // `RunEvent::Opened`, which `tauri-plugin-deep-link` forwards
            // as a `deep-link://new-url` event. Feeding that into the
            // very same `PENDING_LAUNCHES` queue the single-instance
            // callback above uses — rather than also polling
            // `deep_link().get_current()` for the launch that opened
            // Linh in the first place — keeps there being exactly one
            // dispatch per URL: once this listener is registered (here,
            // before anything below that could block), every `Opened`
            // event is either queued (not ready yet) or dispatched
            // immediately (already ready), the same as a second launch.
            #[cfg(target_os = "macos")]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let app_for_listener = app_handle.clone();
                app_handle.deep_link().on_open_url(move |event| {
                    let received_at = Instant::now();
                    let to_dispatch = {
                        let mut registry = PENDING_LAUNCHES.lock().unwrap();
                        routable_launches_to_dispatch(&mut registry, received_at, &event.urls())
                    };
                    if let Some(state) = app_for_listener.try_state::<AppState>() {
                        for args in to_dispatch {
                            dispatch_launch(&app_for_listener, &state, &args, received_at);
                        }
                    }
                });
            }

            let menu = tray::build_initial(&app_handle, &state_handle)?;
            let tray_icon =
                Image::from_bytes(TRAY_ICON_BYTES).expect("tray icon asset is a valid image");
            let tray_builder = TrayIconBuilder::with_id(tray::TRAY_ID)
                .menu(&menu)
                .icon(tray_icon);
            #[cfg(target_os = "macos")]
            let tray_builder = tray_builder.icon_as_template(true);
            tray_builder
                .on_menu_event(|app, event| {
                    let id = event.id.as_ref();
                    if let Some(index) = id.strip_prefix("primary:") {
                        handle_primary_pick(app, index);
                        return;
                    }
                    match id {
                        "settings" => {
                            let state = app.state::<AppState>();
                            settings_window::show_or_create(app, &state.dirs);
                        }
                        "quit" => app.exit(0),
                        _ => {}
                    }
                })
                .build(app)?;

            #[cfg(target_os = "linux")]
            if let Some(prompt_window) = app_handle.get_webview_window("prompt") {
                let dirs_for_err = state_handle.dirs.clone();
                let scheduled = prompt_window.with_webview(|webview| {
                    webkit_tune::tune_webview(webview.inner());
                });
                if let Err(err) = scheduled {
                    platform::logging::log_line(
                        &dirs_for_err,
                        &format!("webkit_tune: with_webview failed: {err}"),
                    );
                }
            }

            mem_profile::spawn_if_enabled(&app_handle, state_handle.dirs.clone());

            tauri::async_runtime::spawn(updates::run_scheduler(app_handle.clone()));

            // First launch: an http(s) URL in argv is routed immediately
            // (no window shown, Linh stays resident in the tray);
            // otherwise the settings window is created (first time) or
            // shown.
            let args: Vec<String> = std::env::args().collect();
            dispatch_launch(&app_handle, &state_handle, &args, process_start);

            // Drain and dispatch whatever raced in before this point,
            // oldest first, then mark the registry ready — all while
            // holding its lock continuously, so a newer single-instance
            // callback blocks (on the same lock) until these are fully
            // dispatched rather than possibly racing ahead of them.
            {
                let mut registry = PENDING_LAUNCHES.lock().unwrap();
                for (received_at, args) in drain_pending(&mut registry) {
                    dispatch_launch(&app_handle, &state_handle, &args, received_at);
                }
                mark_ready(&mut registry);
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_browsers,
            commands::get_config,
            commands::save_config,
            commands::get_platform_caps,
            commands::is_default_browser,
            commands::set_default_browser,
            commands::get_prompt_url,
            commands::prompt_choose,
            commands::prompt_cancel,
            commands::list_presets,
            commands::get_icon,
            commands::get_update_status,
            commands::check_for_updates_now,
            commands::install_update,
            commands::open_release_page,
        ])
        .run(tauri::generate_context!())
        .expect("error while running linh");
}

fn handle_primary_pick(app: &AppHandle, index_str: &str) {
    let Ok(index) = index_str.parse::<usize>() else {
        return;
    };
    let state = app.state::<AppState>();
    let target = state.primary_targets.lock().unwrap().get(index).cloned();
    let Some(target) = target else {
        return;
    };

    if let Err(err) = state.update_config(|cfg| cfg.primary = target) {
        platform::logging::log_line(&state.dirs, &format!("failed to save config: {err}"));
        return;
    }
    tray::sync_checked_state(&state);
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[test]
    fn each_routable_url_in_a_batch_dispatches_separately_in_order_when_ready() {
        let mut registry: PendingRegistry = None; // ready
        let urls = vec![url("https://a.example/one"), url("https://b.example/two")];

        let dispatched = routable_launches_to_dispatch(&mut registry, Instant::now(), &urls);

        assert_eq!(
            dispatched,
            vec![
                vec!["linh".to_string(), "https://a.example/one".to_string()],
                vec!["linh".to_string(), "https://b.example/two".to_string()],
            ]
        );
    }

    #[test]
    fn a_batch_is_queued_in_order_as_separate_launches_when_not_ready() {
        let mut registry: PendingRegistry = Some(Vec::new());
        let urls = vec![url("https://a.example/one"), url("https://b.example/two")];

        let dispatched = routable_launches_to_dispatch(&mut registry, Instant::now(), &urls);

        assert!(dispatched.is_empty(), "nothing is ready to dispatch yet");
        let queued = registry.unwrap();
        assert_eq!(queued.len(), 2, "each URL queues as its own launch");
        assert_eq!(
            queued[0].1,
            vec!["linh".to_string(), "https://a.example/one".to_string()]
        );
        assert_eq!(
            queued[1].1,
            vec!["linh".to_string(), "https://b.example/two".to_string()]
        );
    }

    #[test]
    fn rejected_urls_in_the_batch_are_dispatched_for_notification() {
        let mut registry: PendingRegistry = None; // ready
        let urls = vec![url("mailto:foo@bar.com"), url("https://example.com/")];

        let dispatched = routable_launches_to_dispatch(&mut registry, Instant::now(), &urls);

        assert_eq!(
            dispatched,
            vec![
                vec!["linh".to_string(), "mailto:foo@bar.com".to_string()],
                vec!["linh".to_string(), "https://example.com/".to_string()]
            ]
        );
    }

    #[test]
    fn file_batch_dispatches_each_document() {
        let dir = std::env::temp_dir().join(format!("linh-mac-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("one.html");
        let second = dir.join("two.xhtml");
        std::fs::write(&first, "one").unwrap();
        std::fs::write(&second, "two").unwrap();
        let urls = vec![
            url::Url::from_file_path(&first).unwrap(),
            url::Url::from_file_path(&second).unwrap(),
        ];
        let mut registry: PendingRegistry = None;
        let dispatched = routable_launches_to_dispatch(&mut registry, Instant::now(), &urls);
        assert_eq!(dispatched.len(), 2);
        for (args, expected) in dispatched.iter().zip(urls.iter()) {
            assert_eq!(
                url_intake::select_launch(args, &dir),
                url_intake::LaunchInput::Route(expected.to_string())
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enqueue_while_pending_is_queued_not_handed_back() {
        let mut registry: PendingRegistry = Some(Vec::new());

        let result = enqueue_if_pending(&mut registry, Instant::now(), vec!["a".to_string()]);

        assert!(result.is_none(), "must be queued, not handed back");
        assert_eq!(registry.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn drain_pending_returns_queued_items_in_order_and_stays_not_ready() {
        let mut registry: PendingRegistry = Some(Vec::new());
        enqueue_if_pending(&mut registry, Instant::now(), vec!["first".to_string()]);
        enqueue_if_pending(&mut registry, Instant::now(), vec!["second".to_string()]);

        let drained = drain_pending(&mut registry);

        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].1, vec!["first".to_string()]);
        assert_eq!(drained[1].1, vec!["second".to_string()]);
        // drain_pending alone must NOT mark the registry ready: a
        // caller must still call mark_ready only after dispatching.
        assert!(
            registry.is_some(),
            "registry must still be pending (Some) right after draining, before mark_ready"
        );
        assert!(registry.unwrap().is_empty());
    }

    #[test]
    fn drain_pending_on_an_empty_pending_registry_returns_nothing() {
        let mut registry: PendingRegistry = Some(Vec::new());
        assert!(drain_pending(&mut registry).is_empty());
        assert!(registry.is_some());
    }

    #[test]
    fn mark_ready_after_drain_marks_the_registry_ready() {
        let mut registry: PendingRegistry = Some(Vec::new());
        enqueue_if_pending(&mut registry, Instant::now(), vec!["first".to_string()]);

        let drained = drain_pending(&mut registry);
        assert_eq!(drained.len(), 1);
        mark_ready(&mut registry);

        assert!(registry.is_none(), "registry must be marked ready (None)");
    }

    #[test]
    fn enqueue_after_ready_is_refused_so_caller_routes_directly() {
        let mut registry: PendingRegistry = Some(Vec::new());
        mark_ready(&mut registry); // registry is now ready (None).

        let args = vec!["late".to_string()];
        let handed_back = enqueue_if_pending(&mut registry, Instant::now(), args.clone());

        assert_eq!(
            handed_back,
            Some(args),
            "must hand args back for the caller to route, never silently drop them"
        );
    }

    #[test]
    fn mark_ready_is_idempotent_once_already_ready() {
        let mut registry: PendingRegistry = None;
        mark_ready(&mut registry);
        assert!(registry.is_none());
    }
}
