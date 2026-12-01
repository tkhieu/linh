#!/usr/bin/env python3
"""Run the shared real-browser profile scenarios on hosted macOS/Windows VMs."""

import argparse
import configparser
import json
import os
from pathlib import Path
import plistlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

import psutil

sys.path.insert(0, str(Path(__file__).resolve().parent))
from run import HitHandler, PORT, history_has, wait_until  # noqa: E402
import http.server  # noqa: E402


MAC = {
    "chrome-stable": ("Google Chrome", "Google Chrome", "com.google.chrome", "Google/Chrome", "chromium"),
    "chrome-beta": ("Google Chrome Beta", "Google Chrome Beta", "com.google.chrome.beta", "Google/Chrome Beta", "chromium"),
    "chrome-unstable": ("Google Chrome Canary", "Google Chrome Canary", "com.google.chrome.canary", "Google/Chrome Canary", "chromium"),
    "chromium": ("Chromium", "Chromium", "org.chromium.chromium", "Chromium", "chromium"),
    "edge": ("Microsoft Edge", "Microsoft Edge", "com.microsoft.edgemac", "Microsoft Edge", "chromium"),
    "brave": ("Brave Browser", "Brave Browser", "com.brave.browser", "BraveSoftware/Brave-Browser", "chromium"),
    "vivaldi": ("Vivaldi", "Vivaldi", "com.vivaldi.vivaldi", "Vivaldi", "chromium"),
    "opera": ("Opera", "Opera", "com.operasoftware.opera", "com.operasoftware.Opera", "chromium"),
    "yandex": ("Yandex", "Yandex", "ru.yandex.desktop.yandex-browser", "Yandex/YandexBrowser", "chromium"),
    "firefox": ("Firefox", "firefox", "org.mozilla.firefox", "Firefox", "firefox"),
    "librewolf": ("LibreWolf", "librewolf", "net.librewolf.librewolf", "librewolf", "firefox"),
    "zen": ("Zen", "zen", "app.zen-browser.zen", "zen", "firefox"),
}
WIN = {
    "chrome-stable": ("Google/Chrome/Application/chrome.exe", "Google/Chrome/User Data", "chrome", "chromium"),
    "chrome-beta": ("Google/Chrome Beta/Application/chrome.exe", "Google/Chrome Beta/User Data", "chrome beta", "chromium"),
    "chrome-unstable": ("Google/Chrome Dev/Application/chrome.exe", "Google/Chrome Dev/User Data", "chrome dev", "chromium"),
    "chromium": ("Chromium/Application/chrome.exe", "Chromium/User Data", "chromium", "chromium"),
    "edge": ("Microsoft/Edge/Application/msedge.exe", "Microsoft/Edge/User Data", "edge", "chromium"),
    "brave": ("BraveSoftware/Brave-Browser/Application/brave.exe", "BraveSoftware/Brave-Browser/User Data", "brave", "chromium"),
    "vivaldi": ("Vivaldi/Application/vivaldi.exe", "Vivaldi/User Data", "vivaldi", "chromium"),
    "opera": ("Opera/opera.exe", "Opera Software/Opera Stable", "opera", "chromium"),
    "yandex": ("Yandex/YandexBrowser/Application/browser.exe", "Yandex/YandexBrowser/User Data", "yandex", "chromium"),
    "firefox": ("Mozilla Firefox/firefox.exe", "Mozilla/Firefox", "firefox", "firefox"),
    "librewolf": ("LibreWolf/librewolf.exe", "librewolf", "librewolf", "firefox"),
    "zen": ("Zen Browser/zen.exe", "zen", "zen", "firefox"),
}
WIN_INSTALLERS = {
    "chrome-stable": "googlechrome", "chrome-beta": "googlechromebeta",
    "chrome-unstable": "googlechromedev", "chromium": "chromium",
    "brave": "brave", "vivaldi": "vivaldi", "opera": "opera",
    "firefox": "firefox", "librewolf": "librewolf", "zen": "zen-browser",
    "yandex": "yandexbrowser",
}
MAC_APPLICATIONS = Path("/Applications")


class BrowserInstallAnomaly(RuntimeError):
    """An installed browser is present but cannot be exercised as expected."""


def process_command(command, env, timeout=60):
    result = subprocess.run(command, env=env, capture_output=True, text=True,
                            encoding="utf-8", errors="replace", timeout=timeout)
    if result.returncode:
        raise RuntimeError(f"{command[0]} exited {result.returncode}: {result.stderr[-800:]}")
    return result.stdout


def kill_process(process):
    if process is None:
        return
    try:
        parent = psutil.Process(process.pid)
        children = parent.children(recursive=True)
        for child in children:
            child.terminate()
        parent.terminate()
        _, alive = psutil.wait_procs(children + [parent], timeout=5)
        for child in alive:
            child.kill()
    except psutil.NoSuchProcess:
        pass


def stop_home_processes(home):
    marker = str(home).lower()
    for proc in psutil.process_iter(["pid", "cmdline"]):
        if proc.pid == os.getpid():
            continue
        try:
            args = proc.info["cmdline"] or []
            associated = any(marker in arg.lower() for arg in args)
            if not associated:
                env = proc.environ()
                associated = any(env.get(key, "").lower() == marker
                                 for key in ("HOME", "USERPROFILE"))
            if associated:
                proc.terminate()
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            pass


def stop_program_processes(program):
    executable = str(Path(program).resolve()).lower()
    matched = []
    for proc in psutil.process_iter(["exe"]):
        try:
            if proc.info["exe"] and str(Path(proc.info["exe"]).resolve()).lower() == executable:
                proc.terminate()
                matched.append(proc)
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            pass
    _, alive = psutil.wait_procs(matched, timeout=5)
    for proc in alive:
        try:
            proc.kill()
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass
    psutil.wait_procs(alive, timeout=5)


def windows_chrome_state(case, program, root, phase, env):
    if case["browser"] not in ("chrome-stable", "chrome-unstable"):
        return
    script = ("$install = $env:LINH_E2E_BROWSER_INSTALL_DIR; "
              "Get-CimInstance Win32_Process | Where-Object { "
              "$_.ExecutablePath -and $_.ExecutablePath.StartsWith("
              "$install, [StringComparison]::OrdinalIgnoreCase) } | "
              "Select-Object ProcessId, ParentProcessId, ExecutablePath, CommandLine | "
              "ConvertTo-Json -Compress -Depth 3")
    try:
        processes = process_command(
            ["pwsh", "-NoProfile", "-Command", script],
            {**env, "LINH_E2E_BROWSER_INSTALL_DIR": str(Path(program).parent)}, 30)
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        processes = f"process query failed: {error}"
    state_path = root / "Local State"
    try:
        state = json.loads(state_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        state = {"read_error": str(error)}

    def key(*parts):
        value = state
        for part in parts:
            value = value.get(part) if isinstance(value, dict) else None
        return value

    locks = sorted(str(path.relative_to(root)) for parent in (root, root / case["landing"])
                   if parent.is_dir() for path in parent.iterdir()
                   if "lock" in path.name.lower() or "singleton" in path.name.lower())
    fields = {"profile.last_used": key("profile", "last_used"),
              "profile.last_active_profiles": key("profile", "last_active_profiles"),
              "profile.picker_shown": key("profile", "picker_shown"),
              "browser.enabled_labs_experiments": key("browser", "enabled_labs_experiments"),
              "background_mode.enabled": key("background_mode", "enabled")}
    preferences = root / case["landing"] / "Preferences"
    if preferences.is_file():
        try:
            profile_state = json.loads(preferences.read_text(encoding="utf-8"))
            fields["Preferences.background_mode.enabled"] = profile_state.get("background_mode", {}).get("enabled")
        except (OSError, ValueError) as error:
            fields["Preferences.read_error"] = str(error)
    actual_root = Path(os.environ["LOCALAPPDATA"]) / WIN[case["browser"]][1]
    fields["runner_root"] = str(actual_root)
    fields["runner_root_is_junction"] = actual_root.is_junction()
    fields["runner_root_is_symlink"] = actual_root.is_symlink()
    fields["runner_root_Local_State"] = (actual_root / "Local State").is_file()
    fields["runner_root_First_Run"] = (actual_root / "First Run").is_file()
    fields["runner_root_Profile_1_History"] = (actual_root / "Profile 1" / "History").is_file()
    print(f"WIN-STATE {case['browser']} {phase}: root={root} "
          f"locks={locks!r} fields={fields!r} processes={processes.strip() or '[]'}",
          file=sys.stderr, flush=True)


def mount_mac_directory(real_home, scratch, relative, mounts):
    destination = real_home / relative
    target = scratch / relative
    backup = scratch / "original" / relative
    target.mkdir(parents=True)
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists() or destination.is_symlink():
        backup.parent.mkdir(parents=True, exist_ok=True)
        destination.rename(backup)
    mounts.append((destination, backup))
    destination.symlink_to(target, target_is_directory=True)
    return destination


def restore_mac_mounts(mounts):
    for destination, backup in reversed(mounts):
        destination.unlink(missing_ok=True)
        if backup.exists() or backup.is_symlink():
            backup.rename(destination)


def setup(case, os_name):
    home = Path(tempfile.mkdtemp(prefix=f"linh-e2e-{case['browser']}-")).resolve()
    env = os.environ.copy()
    mounts = []
    if os_name == "macos":
        # LaunchServices runs apps in the runner's GUI user session. Changing
        # launchd's HOME prevents open(1) from completing on hosted macOS.
        # Mount only the catalogs and Linh directories into that disposable
        # user's home, restoring anything that was there after each case.
        real_home = Path(os.environ["HOME"]).resolve()
        support = "Library/Application Support"
        try:
            mount_mac_directory(real_home, home, f"{support}/{MAC[case['browser']][3]}", mounts)
            config = mount_mac_directory(real_home, home, f"{support}/Linh", mounts)
            state = mount_mac_directory(real_home, home, "Library/Logs/Linh", mounts)
        except Exception:
            restore_mac_mounts(mounts)
            shutil.rmtree(home, ignore_errors=True)
            raise
    else:
        env["HOME"] = str(home)
        env["USERPROFILE"] = str(home)
        env["APPDATA"] = str(home / "AppData/Roaming")
        env["LOCALAPPDATA"] = str(home / "AppData/Local")
        config = Path(env["APPDATA"]) / "Linh"
        state = Path(env["LOCALAPPDATA"]) / "Linh"
    try:
        config.mkdir(parents=True, exist_ok=True)
        state.mkdir(parents=True, exist_ok=True)
    except Exception:
        restore_mac_mounts(mounts)
        shutil.rmtree(home, ignore_errors=True)
        raise
    return home, env, config, state, mounts


def mount_windows_chrome_dev_data(home, root):
    # Chrome Dev on the hosted image chooses the runner account's real
    # LocalAppData even when Linh and the browser inherit our test environment.
    # Redirect only its data root, and only on a disposable Windows runner.
    if os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Chrome Dev data mount requires a disposable Windows runner")
    actual = Path(os.environ["LOCALAPPDATA"]) / WIN["chrome-unstable"][1]
    backup = home / "original" / "chrome-dev-user-data"
    root.mkdir(parents=True, exist_ok=True)
    actual.parent.mkdir(parents=True, exist_ok=True)
    had_original = actual.exists()
    if had_original:
        backup.parent.mkdir(parents=True, exist_ok=True)
        actual.rename(backup)
    try:
        try:
            actual.symlink_to(root, target_is_directory=True)
        except OSError:
            result = subprocess.run(["cmd", "/d", "/c", "mklink", "/J", str(actual), str(root)],
                                    capture_output=True, text=True, encoding="utf-8",
                                    errors="replace", timeout=15)
            if result.returncode:
                raise RuntimeError(f"Chrome Dev junction failed: {result.stderr[-500:]}")
    except Exception:
        if had_original:
            backup.rename(actual)
        raise
    print(f"WIN-MOUNT Chrome Dev {actual} -> {root}; backed_up={had_original}",
          file=sys.stderr, flush=True)
    return actual, backup, had_original


def restore_windows_chrome_dev_data(mount):
    actual, backup, had_original = mount
    if actual.is_junction():
        actual.rmdir()
    elif actual.is_symlink():
        actual.unlink()
    else:
        raise RuntimeError(f"Chrome Dev data mount disappeared: {actual}")
    if had_original:
        backup.rename(actual)


def browser_info(case, os_name, home, env):
    key = case["browser"]
    if os_name == "macos":
        app_name, exe_name, browser_id, subdir, family = MAC[key]
        app = MAC_APPLICATIONS / f"{app_name}.app"
        if not app.is_dir():
            return None, "application bundle unavailable"
        info_path = app / "Contents/Info.plist"
        with info_path.open("rb") as stream:
            actual_id = plistlib.load(stream).get("CFBundleIdentifier", "").lower()
        if actual_id != browser_id:
            raise BrowserInstallAnomaly(f"unexpected bundle ID {actual_id}: {app}")
        program = app / "Contents/MacOS" / exe_name
        if not program.is_file():
            raise BrowserInstallAnomaly(f"browser executable unavailable: {program}")
        root = Path(env["HOME"]) / "Library/Application Support" / subdir
        return (str(program), browser_id, root, family), ""
    exe_subdir, root_subdir, identity, family = WIN[key]
    # Per-user installers use the runner account's real LocalAppData for the
    # executable even though browser profile data lives under the test home.
    bases = [Path(env["LOCALAPPDATA"]), Path(os.environ["LOCALAPPDATA"]),
             Path(os.environ.get("PROGRAMFILES", "C:/Program Files")),
             Path(os.environ.get("PROGRAMFILES(X86)", "C:/Program Files (x86)"))]
    program = next((base / exe_subdir for base in bases if (base / exe_subdir).is_file()), None)
    if program is None:
        package = WIN_INSTALLERS.get(key)
        if package is None:
            raise BrowserInstallAnomaly(f"preinstalled browser executable unavailable: {exe_subdir}")
        status_file = Path(os.environ.get("RUNNER_TEMP", "")) / "linh-browser-installs.json"
        statuses = json.loads(status_file.read_text(encoding="utf-8-sig")) if status_file.is_file() else {}
        status = statuses.get(package, {})
        if status.get("installed"):
            raise BrowserInstallAnomaly(
                f"installer succeeded; executable lookup path missing: {exe_subdir}")
        if not status:
            raise BrowserInstallAnomaly(f"executable and installer status unavailable: {exe_subdir}")
        if status.get("wingetExit") == -1978335215:
            return None, "WinGet installer hash mismatch (Chocolatey package unavailable)"
        return None, (f"optional installers unavailable: Chocolatey={status.get('chocoExit')} "
                      f"WinGet={status.get('wingetExit')}")
    base = Path(env["APPDATA"]) if key in ("firefox", "librewolf", "zen", "opera") else Path(env["LOCALAPPDATA"])
    root = base / root_subdir
    return (str(program), identity, root, family), ""


def chromium_profiles(case, program, root, env, home):
    state_path = root / "Local State"

    def headless(ident):
        flags = [program, "--headless=new", "--disable-gpu", "--no-first-run",
                 "--no-default-browser-check", f"--user-data-dir={root}",
                 f"--profile-directory={ident}", "about:blank"]
        proc = subprocess.Popen(flags, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            def created():
                try:
                    state = json.loads(state_path.read_text(encoding="utf-8"))
                    return ident in state["profile"]["info_cache"] and (root / ident / "Preferences").is_file()
                except (OSError, ValueError, KeyError):
                    return False
            wait_until(created, 60, f"browser-created {ident}")
        finally:
            kill_process(proc)
            stop_home_processes(home)

    for profile in case["profiles"]:
        headless(profile["id"])
    state = json.loads(state_path.read_text(encoding="utf-8"))
    for profile in case["profiles"]:
        entry = state["profile"]["info_cache"][profile["id"]]
        entry["name"] = profile["name"]
        entry["is_using_default_name"] = False
    state_path.write_text(json.dumps(state, ensure_ascii=False), encoding="utf-8")
    headless(case["profiles"][0]["id"])
    accepted = json.loads(state_path.read_text(encoding="utf-8"))["profile"]["info_cache"]
    for profile in case["profiles"]:
        assert accepted[profile["id"]]["name"] == profile["name"], "browser changed display name"
    return {p["id"]: root / p["id"] for p in case["profiles"]}


def prewarm_chromium(case, os_name, program, root, env):
    # A headless-created profile can still trigger a browser's first GUI
    # window/onboarding flow. Finish that cold startup before testing URL
    # delivery, then close the disposable browser instance.
    flags = [f"--profile-directory={case['landing']}", "--single-argument", "about:blank"]
    if os_name == "macos":
        app = str(Path(program).parents[2])
        process_command(["/usr/bin/open", "-n", "-a", app, "--args", *flags], env, 30)
    else:
        process = subprocess.Popen([program, *flags], env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if process.poll() not in (None, 0):
            raise RuntimeError(f"GUI prewarm exited {process.returncode}: {program}")
    executable = str(Path(program).resolve()).casefold()

    def started():
        for process in psutil.process_iter(["exe", "cmdline"]):
            try:
                args = process.info["cmdline"] or []
                if (process.info["exe"]
                        and str(Path(process.info["exe"]).resolve()).casefold() == executable
                        and f"--profile-directory={case['landing']}" in args
                        and not any(arg.startswith("--type=") or arg.startswith("--headless")
                                    for arg in args)):
                    return True
            except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
                pass
        return False

    wait_until(started, 60, f"GUI main process with {case['landing']} for {case['browser']}")
    time.sleep(8)
    stop_program_processes(program)
    if os_name == "windows" and case["browser"] == "chrome-unstable":
        # Confirm the normal Windows launch path now uses the redirected data
        # root and accepts a URL before asking Linh to route its own token.
        warm_path = f"/prewarm-{case['browser']}"
        HitHandler.hits.discard(warm_path)
        direct = subprocess.Popen([program, f"--profile-directory={case['landing']}",
                                   "--single-argument", f"http://127.0.0.1:{PORT}{warm_path}"],
                                  env=env, stdout=subprocess.DEVNULL,
                                  stderr=subprocess.DEVNULL)
        try:
            wait_until(lambda: warm_path in HitHandler.hits, 45,
                       f"normal Chrome Dev prewarm HTTP hit at {root}")
        except AssertionError:
            windows_chrome_state(case, program, root, "normal-prewarm-failed", env)
            raise
        finally:
            kill_process(direct)
            stop_program_processes(program)
    # Vivaldi can rewrite the display name during its first GUI startup.
    # Restore the names the browser accepted during real profile creation
    # before checking Linh's discovery output.
    state_path = root / "Local State"
    state = json.loads(state_path.read_text(encoding="utf-8"))
    for profile in case["profiles"]:
        entry = state["profile"]["info_cache"][profile["id"]]
        entry["name"] = profile["name"]
        entry["is_using_default_name"] = False
    state_path.write_text(json.dumps(state, ensure_ascii=False), encoding="utf-8")
    print(f"prewarmed GUI {case['browser']} / {case['landing']}", file=sys.stderr, flush=True)


def firefox_profiles(case, program, root, env, home):
    if case.get("provision") == "firefox-group-fixture":
        # The fixture was created by the real Firefox selectable-profile service.
        fixture = Path("tests/e2e/fixtures/firefox-group")
        root.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(fixture, root, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("capture.json"))
        metadata = json.loads((fixture / "capture.json").read_text(encoding="utf-8"))
        return {p["path"]: root / p["path"] for p in metadata["profiles"]}
    paths = {}
    for profile in case["profiles"]:
        directory = home / "profiles" / case["browser"] / profile["id"]
        directory.parent.mkdir(parents=True, exist_ok=True)
        process_command([program, "-CreateProfile", f"{profile['name']} {directory}"], env, 90)
        wait_until(directory.is_dir, 20, "Firefox-created profile")
        paths[profile["id"]] = directory
    ini = configparser.ConfigParser()
    ini.read(root / "profiles.ini", encoding="utf-8")
    names = {ini[s].get("Name") for s in ini.sections() if s.startswith("Profile")}
    assert {p["name"] for p in case["profiles"]}.issubset(names), f"browser catalog names {names}"
    return paths


def discovered(binary, env):
    output = process_command([binary], {**env, "LINH_E2E_DUMP_PROFILES": "1"}, 60)
    return json.loads(output)


def browser_id_for(case, os_name, identity, found, program):
    if os_name == "macos":
        return identity
    candidates = [browser["id"] for browser in found if identity in browser["id"].lower()]
    # Stable, beta and dev must not select one another.
    if identity in ("chrome", "edge", "opera", "firefox"):
        candidates = [ident for ident in candidates if not any(
            suffix in ident for suffix in ("beta", "dev", "sxs", "canary", "nightly", "esr", "gx"))]
    by_executable = [browser["id"] for browser in found
                     if str(program).casefold() in
                     browser.get("install", {}).get("native", {}).get("exec", "").casefold()]
    candidates = [ident for ident in candidates if ident in by_executable] or by_executable
    assert len(candidates) == 1, f"registry identity {identity}: {candidates}"
    return candidates[0]


def target_id(family, path, ident):
    if family == "chromium":
        return ident
    resolved = str(path.resolve())
    # Rust's std::fs::canonicalize returns Windows verbatim paths. The
    # discovered ID is the contract the config must route with.
    if os.name == "nt" and not resolved.startswith("\\\\?\\"):
        resolved = "\\\\?\\" + resolved
    return "firefox-path:" + resolved


def write_config(case, config, browser_id, token, profiles, family):
    first = case["profiles"][0]["id"]
    selected = case["landing"]
    primary = target_id(family, profiles[first], first)
    target = target_id(family, profiles[selected], selected)
    value = (f'prompt_mode = "never"\ncheck_for_updates = false\n'
             f'\n[primary]\nbrowser = {json.dumps(browser_id)}\nprofile = {json.dumps(primary, ensure_ascii=False)}\nprivate = false\n'
             f'\n[[rules]]\nname = "e2e-{token}"\nmatch = ["127.0.0.1"]\n'
             f'open_in = {{ browser = {json.dumps(browser_id)}, profile = {json.dumps(target, ensure_ascii=False)}, private = false }}\n')
    (config / "linh.toml").write_text(value, encoding="utf-8")
    return target


def main_pids(program, profile_path):
    result = set()
    for proc in psutil.process_iter(["pid", "exe", "cmdline"]):
        try:
            if (proc.info["exe"] and Path(proc.info["exe"]).name.lower() == Path(program).name.lower()
                    and str(profile_path).lower() in " ".join(proc.info["cmdline"] or []).lower()):
                result.add(proc.pid)
        except (psutil.AccessDenied, psutil.NoSuchProcess):
            pass
    return result


def recent_chromium_urls(directory):
    history = directory / "History"
    if not history.is_file():
        return []
    with tempfile.TemporaryDirectory() as copy_dir:
        snapshot = Path(copy_dir) / "History"
        try:
            for suffix in ("", "-wal", "-shm"):
                source = Path(str(history) + suffix)
                if source.is_file():
                    shutil.copy2(source, Path(str(snapshot) + suffix))
            db = sqlite3.connect(f"file:{snapshot.as_posix()}?mode=ro", uri=True)
            try:
                return [row[0] for row in db.execute(
                    "SELECT url FROM urls ORDER BY last_visit_time DESC LIMIT 8")]
            finally:
                db.close()
        except (OSError, sqlite3.Error) as error:
            return [f"snapshot unavailable: {error}"]


def mac_chromium_diagnostics(case, program, root, profiles, env, url, command):
    app = str(Path(program).parents[2])
    selected = case["landing"]
    print(f"MAC-DIAG {case['browser']} Linh command: {command!r}; "
          f"First Run={(root / 'First Run').is_file()}", file=sys.stderr, flush=True)
    for ident, directory in profiles.items():
        print(f"MAC-DIAG {case['browser']} {ident}: recent URLs "
              f"{recent_chromium_urls(directory)!r}", file=sys.stderr, flush=True)
    stop_program_processes(program)
    for label, flags in (
        ("no-single", []),
        ("with-single-warmed", ["--single-argument"]),
        ("no-first-run", ["--no-first-run", "--no-default-browser-check"]),
        ("explicit-user-data", [f"--user-data-dir={root}", "--no-first-run",
                                "--no-default-browser-check"]),
    ):
        control_url = url + "-diagnostic-" + label
        path = "/" + control_url.rsplit("/", 1)[-1]
        HitHandler.hits.discard(path)
        args = ["/usr/bin/open", "-n", "-a", app, "--args", *flags,
                f"--profile-directory={selected}", control_url]
        try:
            result = subprocess.run(args, env=env, capture_output=True, text=True, timeout=15)
            exit_status = result.returncode
        except subprocess.TimeoutExpired:
            exit_status = "timeout"
        try:
            wait_until(lambda: path in HitHandler.hits, 15, f"{label} direct hit")
            hit = True
        except AssertionError:
            hit = False
        observed = {ident: history_has(profile, "chromium", control_url)
                    for ident, profile in profiles.items()}
        print(f"MAC-DIAG {case['browser']} direct {label}: open={exit_status} "
              f"hit={hit} histories={observed}",
              file=sys.stderr, flush=True)
        stop_program_processes(program)


def windows_chromium_diagnostics(case, program, root, profiles, env, url, command):
    real_root = Path(os.environ["LOCALAPPDATA"]) / WIN[case["browser"]][1]
    print(f"WIN-DIAG {case['browser']} Linh command: {command!r}", file=sys.stderr, flush=True)
    for label, catalog in (("test", root), ("runner", real_root)):
        print(f"WIN-DIAG {case['browser']} {label} root={catalog} "
              f"Local State exists={(catalog / 'Local State').is_file()} "
              f"First Run exists={(catalog / 'First Run').is_file()}",
              file=sys.stderr, flush=True)
        for ident in ("Default", *profiles):
            directory = catalog / ident
            print(f"WIN-DIAG {case['browser']} {label}/{ident}: "
                  f"dir={directory.is_dir()} History={(directory / 'History').is_file()} "
                  f"url={history_has(directory, 'chromium', url)}",
                  file=sys.stderr, flush=True)

    selected = case["landing"]
    controls = (
        ("exact", [command["program"], *command["args"][:-1]]),
        ("no-single-argument", [program, f"--profile-directory={selected}"]),
        ("explicit-user-data-dir", [program, f"--user-data-dir={root}",
                                    f"--profile-directory={selected}"]),
    )
    for label, prefix in controls:
        control_url = url + "-diagnostic-" + label
        path = "/" + control_url.rsplit("/", 1)[-1]
        HitHandler.hits.discard(path)
        process = subprocess.Popen([*prefix, control_url], env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            try:
                wait_until(lambda: path in HitHandler.hits, 15, f"{label} direct hit")
                hit = True
            except AssertionError:
                hit = False
            print(f"WIN-DIAG {case['browser']} direct {label}: hit={hit} "
                  f"exit={process.poll()} target_history="
                  f"{history_has(profiles[selected], 'chromium', control_url)}",
                  file=sys.stderr, flush=True)
        finally:
            kill_process(process)
    stop_program_processes(program)
    for label, flags in (
        ("fresh-no-first-run", ["--no-first-run", "--no-default-browser-check"]),
        ("fresh-headless", ["--headless=new", "--disable-gpu", "--no-first-run"]),
    ):
        control_url = url + "-diagnostic-" + label
        path = "/" + control_url.rsplit("/", 1)[-1]
        HitHandler.hits.discard(path)
        process = subprocess.Popen([program, *flags, f"--user-data-dir={root}",
                                    f"--profile-directory={selected}", control_url], env=env,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            try:
                wait_until(lambda: path in HitHandler.hits, 20, f"{label} direct hit")
                hit = True
            except AssertionError:
                hit = False
            print(f"WIN-DIAG {case['browser']} direct {label}: hit={hit} "
                  f"exit={process.poll()} target_history="
                  f"{history_has(profiles[selected], 'chromium', control_url)}",
                  file=sys.stderr, flush=True)
        finally:
            kill_process(process)
            stop_program_processes(program)


def exercise(case, binary, os_name):
    if case.get("provision") == "both-roots":
        return "skip", "Linux-only legacy/XDG catalog precedence has no native equivalent"
    info, unavailable = None, ""
    home, env, config, state, mounts = setup(case, os_name)
    routed = running = None
    windows_mount = None
    route_log = home / "linh.stderr"
    browser_log = home / "browser.stderr"
    try:
        info, unavailable = browser_info(case, os_name, home, env)
        if info is None:
            return "skip", unavailable
        program, identity, root, family = info
        if os_name == "windows" and case["browser"] == "chrome-unstable":
            windows_mount = mount_windows_chrome_dev_data(home, root)
        profiles = (chromium_profiles if family == "chromium" else firefox_profiles)(
            case, program, root, env, home)
        if os_name == "windows" and family == "chromium":
            windows_chrome_state(case, program, root, "after-profile-creation", env)
        if family == "chromium":
            prewarm_chromium(case, os_name, program, root, env)
        if os_name == "windows" and family == "chromium":
            windows_chrome_state(case, program, root, "after-prewarm", env)
        found = discovered(binary, env)
        browser_id = browser_id_for(case, os_name, identity, found, program)
        browser = next((item for item in found if item["id"] == browser_id), None)
        assert browser is not None, f"Linh did not discover {browser_id}"
        expected = [(target_id(family, profiles[p["id"]], p["id"]), p["name"]) for p in case["profiles"]]
        actual = [(p["id"], p["display_name"]) for p in browser["profiles"]]
        assert actual == expected, f"discovery: expected {ascii(expected)}, got {ascii(actual)}"
        token = f"{os_name}-{case['browser']}-{case['name']}"
        path = "/" + token
        url = f"http://127.0.0.1:{PORT}{path}"
        target = write_config(case, config, browser_id, token, profiles, family)
        HitHandler.hits.discard(path)
        before = set()
        if not case.get("running_profile"):
            probe_env = {**env, "LINH_E2E_PROBE_COMMAND": json.dumps(
                {"browser": browser_id, "profile": target, "private": False})}
            command = json.loads(process_command([binary], probe_env, 60))
            print(f"launch {case['browser']}: {json.dumps(command, ensure_ascii=True)}",
                  file=sys.stderr, flush=True)
        if case.get("running_profile"):
            profile = profiles[case["landing"]]
            browser_stderr = browser_log.open("wb")
            running = subprocess.Popen([program, "--profile", str(profile), "about:blank"],
                                       env=env, stdout=subprocess.DEVNULL, stderr=browser_stderr)
            browser_stderr.close()
            wait_until(lambda: bool(main_pids(program, profile)), 40, "running Firefox main process")
            lock_name = ".parentlock" if os_name == "macos" else "parent.lock"
            wait_until(lambda: (profile / lock_name).exists(), 40, "running Firefox profile lock")
            probe_env = {**env, "LINH_E2E_PROBE_COMMAND": json.dumps(
                {"browser": browser_id, "profile": target, "private": False})}
            command = {}

            def lock_detected():
                nonlocal command
                command = json.loads(process_command([binary], probe_env, 60))
                return "--new-instance" not in command["args"]

            try:
                wait_until(lock_detected, 40, "Linh running-profile lock probe")
            except AssertionError as error:
                raise AssertionError(f"{error}; last command: {command}") from error
            before = main_pids(program, profile)
            assert before, "target Firefox instance exited before route"
            assert "--new-instance" not in command["args"], f"running-profile probe used --new-instance: {command}"
            profile_arg = str(profile) if os_name == "windows" else target.removeprefix("firefox-path:")
            assert "--profile" in command["args"] and profile_arg in command["args"], f"probe lost profile: {command}"
            print(f"probe {case['browser']}: {json.dumps(command, ensure_ascii=False)}", file=sys.stderr, flush=True)
        if os_name == "windows" and family == "chromium":
            windows_chrome_state(case, program, root, "before-route", env)
        linh_stderr = route_log.open("wb")
        routed = subprocess.Popen([binary, url], env=env, stdout=subprocess.DEVNULL, stderr=linh_stderr)
        linh_stderr.close()
        wait_until(lambda: path in HitHandler.hits, 75, f"HTTP hit {path}")
        observed = {}

        def landing_matches():
            nonlocal observed
            observed = {ident: history_has(profile, family, url)
                        for ident, profile in profiles.items()}
            return all(present == (ident == case["landing"])
                       for ident, present in observed.items())

        try:
            wait_until(landing_matches, 35, "expected profile history only")
        except AssertionError as error:
            raise AssertionError(f"{error}; observed histories: {observed}") from error
        if running:
            time.sleep(2)
            after = main_pids(program, profiles[case["landing"]])
            print(f"instance {case['browser']}: before={sorted(before)} after={sorted(after)}",
                  file=sys.stderr, flush=True)
            assert after == before, "running Firefox instance changed during route"
            errors = browser_log.read_text(errors="replace") + route_log.read_text(errors="replace")
            assert "already running" not in errors.lower(), f"Firefox already-running error: {errors[-400:]}"
        return "pass", ""
    except BrowserInstallAnomaly as error:
        print(f"FAIL {case['browser']} / {case['name']}: {error}", file=sys.stderr, flush=True)
        return "provision-fail", str(error)
    except AssertionError as error:
        if (os_name == "macos" and case["browser"] == "chrome-stable"
                and "HTTP hit" in str(error) and "profiles" in locals() and "command" in locals()):
            try:
                mac_chromium_diagnostics(case, program, root, profiles, env, url, command)
            except Exception as diagnostic_error:
                print(f"MAC-DIAG {case['browser']} failed: {diagnostic_error}",
                      file=sys.stderr, flush=True)
        if (os_name == "windows" and info is not None and info[3] == "chromium"
                and ("HTTP hit" in str(error) or "expected profile history" in str(error))
                and "profiles" in locals() and "command" in locals()):
            try:
                windows_chromium_diagnostics(case, program, root, profiles, env, url, command)
            except Exception as diagnostic_error:
                print(f"WIN-DIAG {case['browser']} failed: {diagnostic_error}",
                      file=sys.stderr, flush=True)
        log = state / "linh.log"
        tail = log.read_text(errors="replace")[-600:] if log.is_file() else ""
        stderr = route_log.read_text(errors="replace")[-300:] if route_log.is_file() else ""
        browser_stderr = browser_log.read_text(errors="replace")[-300:] if browser_log.is_file() else ""
        detail = f"{error}; Linh log: {tail}; Linh stderr: {stderr}; browser stderr: {browser_stderr}"
        if info is not None and info[3] == "chromium":
            processes = []
            for process in psutil.process_iter(["exe", "cmdline"]):
                try:
                    if process.info["exe"] and Path(process.info["exe"]).name.lower() == Path(info[0]).name.lower():
                        processes.append((process.pid, process.info["cmdline"]))
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass
            detail += f"; browser processes: {processes[:4]}"
        print(f"FAIL {case['browser']} / {case['name']}: {detail}", file=sys.stderr, flush=True)
        return "fail", detail
    except Exception as error:
        detail = f"harness/provisioning error: {error}"
        print(f"FAIL {case['browser']} / {case['name']}: {detail}", file=sys.stderr, flush=True)
        return "fail", detail
    finally:
        kill_process(routed)
        kill_process(running)
        stop_home_processes(home)
        if windows_mount is not None:
            stop_program_processes(info[0])
            restore_windows_chrome_dev_data(windows_mount)
        if os_name == "macos":
            if info is not None:
                stop_program_processes(info[0])
            restore_mac_mounts(mounts)
        shutil.rmtree(home, ignore_errors=True)


def scenario_result(raw, expected):
    if raw == "provision-fail":
        return "fail"
    if raw == "fail" and expected == "xfail":
        return "xfail"
    if raw == "pass" and expected == "xfail":
        return "xpass"
    return raw


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--os", required=True, choices=("macos", "windows"))
    args = parser.parse_args()
    if args.os == "macos" and os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("macOS profile mounts require a disposable GitHub-hosted runner")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), HitHandler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    rows = []
    try:
        for file in sorted(Path("tests/e2e/scenarios").glob("*.toml")):
            case = tomllib.loads(file.read_text(encoding="utf-8"))
            print(f"Running {case['browser']} / {case['name']}", file=sys.stderr, flush=True)
            raw, detail = exercise(case, args.binary, args.os)
            result = scenario_result(raw, case["expected"])
            rows.append((case["browser"], case["name"], result, detail.replace("\n", " ").replace("|", "/")[:250]))
    finally:
        server.shutdown()
        server.server_close()
    print("| browser | scenario | result | detail |")
    print("|---|---|---|---|")
    for row in rows:
        print("| " + " | ".join(row) + " |")
    required = next(row for row in rows if row[0] == "firefox" and row[1] == "running-second-profile")
    raise SystemExit(1 if required[2] != "pass" or any(row[2] in ("fail", "xpass") for row in rows) else 0)


if __name__ == "__main__":
    main()
