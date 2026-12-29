#!/usr/bin/env python3
"""Container-only, real-browser profile routing assertions."""

import argparse
import configparser
import http.server
import json
import os
from pathlib import Path
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from urllib.parse import quote


PORT = 8765
BROWSERS = {
    "chrome-stable": ("google-chrome-stable", "google-chrome", "chromium"),
    "chrome-beta": ("google-chrome-beta", "google-chrome-beta", "chromium"),
    "chrome-unstable": ("google-chrome-unstable", "google-chrome-unstable", "chromium"),
    "chromium": ("chromium", "chromium", "chromium"),
    "edge": ("microsoft-edge-stable", "microsoft-edge", "chromium"),
    "brave": ("brave-browser", "BraveSoftware/Brave-Browser", "chromium"),
    "vivaldi": ("vivaldi-stable", "vivaldi", "chromium"),
    "opera": ("opera", "opera", "chromium"),
    "yandex": ("yandex-browser", "yandex-browser", "chromium"),
    "firefox": ("firefox", ".config/mozilla/firefox", "firefox"),
    "librewolf": ("librewolf", ".config/librewolf/librewolf", "firefox"),
    "zen": ("zen", ".config/zen", "firefox"),
}


class HitHandler(http.server.BaseHTTPRequestHandler):
    hits = set()

    def do_GET(self):
        self.hits.add(self.path)
        body = b"Linh profile routing e2e\n"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, _format, *_args):
        pass


def wait_until(predicate, timeout, description):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.2)
    raise AssertionError(f"timed out waiting for {description}")


def wait_for_hit(path, process, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path in HitHandler.hits:
            return
        if process.poll() is not None:
            stderr = process.stderr.read().decode(errors="replace")[-500:]
            raise AssertionError(f"Linh exited before HTTP hit: {stderr}")
        time.sleep(0.2)
    raise AssertionError(f"timed out waiting for HTTP hit {path}")


def run(command, env, timeout=60):
    process = subprocess.Popen(command, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, start_new_session=True)
    try:
        stdout, stderr = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        stop_group(process)
        raise AssertionError(f"command timed out: {command[0]}") from None
    if process.returncode:
        raise RuntimeError(f"{command[0]} exited {process.returncode}: {stderr.decode(errors='replace')[-500:]}")
    return stdout.decode(errors="replace")


def stop_group(process):
    if process is None:
        return
    group = process.pid
    try:
        os.killpg(group, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        process.wait(timeout=8)
    except subprocess.TimeoutExpired:
        os.killpg(group, signal.SIGKILL)
        process.wait(timeout=5)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        try:
            os.killpg(group, 0)
        except ProcessLookupError:
            return
        time.sleep(0.1)
    try:
        os.killpg(group, signal.SIGKILL)
    except ProcessLookupError:
        pass


def stop_home_processes(home):
    marker = b"HOME=" + os.fsencode(home) + b"\0"
    path_marker = os.fsencode(home)
    own_pid = os.getpid()

    def pids():
        found = []
        for proc in Path("/proc").iterdir():
            if not proc.name.isdigit() or int(proc.name) == own_pid:
                continue
            try:
                if (marker in (proc / "environ").read_bytes()
                        or path_marker in (proc / "cmdline").read_bytes()):
                    found.append(int(proc.name))
            except (OSError, ProcessLookupError):
                pass
        return found

    for pid in pids():
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if not pids():
            return
        time.sleep(0.1)
    for pid in pids():
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


def setup_env(case):
    home = Path(tempfile.mkdtemp(prefix=f"linh-e2e-{case['browser']}-"))
    env = os.environ.copy()
    env.update({
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local/share"),
        "XDG_STATE_HOME": str(home / ".local/state"),
        "MOZ_DISABLE_CONTENT_SANDBOX": "1",
    })
    (home / ".local/share/applications").mkdir(parents=True)
    (home / ".config/linh").mkdir(parents=True)
    (home / ".local/state").mkdir(parents=True)
    return home, env


def executable(case):
    name = BROWSERS[case["browser"]][0]
    return shutil.which(name) or (shutil.which("chromium-browser") if name == "chromium" else None)


def desktop_entry(case, home, program):
    browser = case["browser"]
    browser_id = "e2e-" + browser
    path = home / ".local/share/applications" / (browser_id + ".desktop")
    flags = " --no-sandbox --no-first-run --no-default-browser-check --disable-dev-shm-usage" if BROWSERS[browser][2] == "chromium" else ""
    path.write_text(
        "[Desktop Entry]\nType=Application\nName=E2E " + browser + "\n"
        + f"Exec={program}{flags} %U\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n",
        encoding="utf-8",
    )
    return browser_id


def chromium_profiles(case, home, env, program):
    root = home / ".config" / BROWSERS[case["browser"]][1]
    state_path = root / "Local State"

    def headless(profile_id):
        args = [program, "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
                "--no-first-run", "--no-default-browser-check", f"--user-data-dir={root}",
                f"--profile-directory={profile_id}", "about:blank"]
        process = subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, start_new_session=True)
        try:
            def created():
                try:
                    state = json.loads(state_path.read_text(encoding="utf-8"))
                    return profile_id in state["profile"]["info_cache"] and (root / profile_id / "Preferences").is_file()
                except (OSError, KeyError, ValueError):
                    return False
            wait_until(created, 45, f"browser-created profile {profile_id}")
        finally:
            stop_group(process)
            stop_home_processes(home)

    for profile in case["profiles"]:
        headless(profile["id"])
    state = json.loads(state_path.read_text(encoding="utf-8"))
    cache = state["profile"]["info_cache"]
    for profile in case["profiles"]:
        cache[profile["id"]]["name"] = profile["name"]
        cache[profile["id"]]["is_using_default_name"] = False
    state_path.write_text(json.dumps(state, ensure_ascii=False), encoding="utf-8")
    # A second real launch validates that the browser accepts the edited name.
    first = case["profiles"][0]["id"]
    headless(first)
    accepted = json.loads(state_path.read_text(encoding="utf-8"))["profile"]["info_cache"]
    for profile in case["profiles"]:
        assert accepted[profile["id"]]["name"] == profile["name"], "browser changed display name"
    return {p["id"]: root / p["id"] for p in case["profiles"]}


def firefox_profiles(case, home, env, program):
    if case.get("provision") == "firefox-group-fixture":
        # This catalog was made by Firefox's own selectable-profile service.
        # Find this build's actual catalog root before copying it in.
        run([program, "--headless", "-CreateProfile", "GroupProbe"], env)
        ini_path = next(home.rglob("profiles.ini"))
        root = ini_path.parent
        shutil.rmtree(root)
        fixture = Path("tests/e2e/fixtures/firefox-group")
        shutil.copytree(fixture, root, ignore=shutil.ignore_patterns("capture.json"))
        metadata = json.loads((fixture / "capture.json").read_text(encoding="utf-8"))
        paths = {p["path"]: root / p["path"] for p in metadata["profiles"]}
        assert set(paths) == {p["id"] for p in case["profiles"]}, "fixture paths differ from scenario"
        return paths
    if case.get("provision") == "both-roots":
        assert case["browser"] == "firefox"
        legacy = home / ".mozilla/firefox"
        xdg = home / ".config/mozilla/firefox"
        legacy.mkdir(parents=True)
        (xdg / "Profiles/shadow").mkdir(parents=True)
        shadow_catalog = "[Profile0]\nName=Shadow\nIsRelative=1\nPath=Profiles/shadow\nDefault=1\n"
        (xdg / "profiles.ini").write_text(shadow_catalog, encoding="utf-8")
    # Keep profile directories outside candidate catalog roots so the
    # browser creates its actual version-specific catalog location.
    root = home / "linh-e2e-profiles" / case["browser"]
    paths = {}
    for profile in case["profiles"]:
        directory = root / "Profiles" / profile["id"]
        directory.parent.mkdir(parents=True, exist_ok=True)
        run([program, "--headless", "-CreateProfile", f"{profile['name']} {directory}"], env)
        assert directory.is_dir(), f"browser did not create {directory}"
        paths[profile["id"]] = directory
    ini_candidates = list(home.rglob("profiles.ini"))
    assert ini_candidates, "browser did not create profiles.ini"
    ini = configparser.ConfigParser()
    ini_path = (home / ".mozilla/firefox/profiles.ini" if case.get("provision") == "both-roots"
                else ini_candidates[0])
    ini.read(ini_path, encoding="utf-8")
    names = {ini[s].get("Name") for s in ini.sections() if s.startswith("Profile")}
    assert {p["name"] for p in case["profiles"]}.issubset(names), "profile names absent from browser catalog"
    if case.get("provision") == "both-roots":
        xdg_catalog = home / ".config/mozilla/firefox/profiles.ini"
        assert xdg_catalog.read_text(encoding="utf-8") == shadow_catalog, "Firefox modified the XDG catalog"
    return paths


def profile_target_id(case, profiles, profile_id):
    return (profile_id if BROWSERS[case["browser"]][2] == "chromium"
            else "firefox-path:" + str(profiles[profile_id].resolve()))


def assert_discovery(binary, case, env, browser_id, profiles):
    dumped = run([binary], {**env, "LINH_E2E_DUMP_PROFILES": "1"}, timeout=30)
    found = next((b for b in json.loads(dumped) if b["id"] == browser_id), None)
    assert found is not None, f"Linh did not discover {browser_id}"
    expected = [(profile_target_id(case, profiles, p["id"]), p["name"]) for p in case["profiles"]]
    actual = [(p.get("id", p.get("dir")), p["display_name"]) for p in found["profiles"]]
    assert actual == expected, f"discovery: expected {expected}, got {actual}"


def write_config(case, home, browser_id, token, profiles):
    # The primary targets profile A. Only the rule selects profile B.
    first = profile_target_id(case, profiles, case["profiles"][0]["id"])
    target = profile_target_id(case, profiles, case["landing"])
    config = (
        'prompt_mode = "never"\ncheck_for_updates = false\n'
        f'\n[primary]\nbrowser = "{browser_id}"\nprofile = {json.dumps(first)}\nprivate = false\n'
        f'\n[[rules]]\nname = "e2e-{token}"\nmatch = ["127.0.0.1"]\n'
        f'open_in = {{ browser = "{browser_id}", profile = {json.dumps(target)}, private = false }}\n'
    )
    (home / ".config/linh/linh.toml").write_text(config, encoding="utf-8")


def history_has(path, family, url):
    database = path / ("History" if family == "chromium" else "places.sqlite")
    if not database.is_file():
        return False
    # Read only the browser's files. SQLite may need its WAL and a writable
    # transient SHM file, so open a copied snapshot and never the source.
    with tempfile.TemporaryDirectory(prefix="linh-e2e-history-") as directory:
        snapshot = Path(directory) / database.name
        try:
            for suffix in ("", "-wal", "-shm"):
                source = Path(str(database) + suffix)
                if source.is_file():
                    shutil.copy2(source, Path(str(snapshot) + suffix))
            connection = sqlite3.connect(f"file:{quote(str(snapshot))}?mode=ro", uri=True)
            try:
                table = "urls" if family == "chromium" else "moz_places"
                return connection.execute(f"SELECT 1 FROM {table} WHERE url = ? LIMIT 1", (url,)).fetchone() is not None
            finally:
                connection.close()
        except (sqlite3.Error, OSError):
            return False


def firefox_main_pids(program, path):
    result = set()
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            args = (proc / "cmdline").read_bytes().decode(errors="replace").split("\0")
        except (OSError, ProcessLookupError):
            continue
        if args and Path(args[0]).name == Path(program).name and str(path) in args:
            result.add(int(proc.name))
    return result


def exercise(case, binary, image):
    if case.get("expected") not in ("pass", "xfail"):
        raise ValueError("scenario expected must be pass or xfail; missing packages skip at runtime")
    program = executable(case)
    if not program:
        return "skip", "browser package unavailable"
    home, env = setup_env(case)
    routed = None
    running = None
    try:
        browser_id = desktop_entry(case, home, program)
        family = BROWSERS[case["browser"]][2]
        try:
            profiles = (chromium_profiles if family == "chromium" else firefox_profiles)(case, home, env, program)
        except Exception as error:
            raise RuntimeError(f"profile provisioning failed: {error}") from error
        assert_discovery(binary, case, env, browser_id, profiles)
        token = image + "-" + case["browser"] + "-" + case["name"]
        path = "/" + token
        url = f"http://127.0.0.1:{PORT}{path}"
        if case.get("local_file"):
            document = home / "Tiếng Việt local.html"
            document.write_text(
                f'<!doctype html><title>Local file route</title><img src="http://127.0.0.1:{PORT}{path}">',
                encoding="utf-8",
            )
            url = document.as_uri()
        write_config(case, home, browser_id, token, profiles)
        HitHandler.hits.discard(path)
        before = set()
        if case.get("running_profile", False):
            target_path = profiles[case["landing"]]
            running = subprocess.Popen([program, "--profile", str(target_path), "about:blank"],
                                       env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                       start_new_session=True)
            wait_until(lambda: bool(firefox_main_pids(program, target_path)), 25, "running Firefox")
            before = firefox_main_pids(program, target_path)
        routed = subprocess.Popen([binary, url], env=env, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, start_new_session=True)
        wait_for_hit(path, routed, 45)
        try:
            wait_until(lambda: history_has(profiles[case["landing"]], family, url),
                       20, "browser navigation commit")
        except AssertionError:
            observed = {key: history_has(directory, family, url)
                        for key, directory in profiles.items()}
            log_path = home / ".local/state/linh/linh.log"
            log = log_path.read_text(errors="replace")[-400:] if log_path.is_file() else ""
            raise AssertionError(f"navigation absent from expected history: {observed}; Linh log: {log}") from None
        if running:
            assert running.poll() is None, "target Firefox process exited during route"
            assert firefox_main_pids(program, profiles[case["landing"]]) == before, "second Firefox main process appeared"
        stop_group(routed)
        if running:
            _, route_stderr = routed.communicate(timeout=5)
            assert b"already running" not in route_stderr.lower(), "Firefox reported an already-running error"
        routed = None
        stop_group(running)
        if running:
            _, browser_stderr = running.communicate(timeout=5)
            assert b"already running" not in browser_stderr.lower(), "Firefox reported an already-running error"
        running = None
        # Browser shutdown checkpoints SQLite. Poll history rather than sleep.
        wait_until(lambda: history_has(profiles[case["landing"]], family, url), 15, "history commit")
        for profile_id, directory in profiles.items():
            present = history_has(directory, family, url)
            assert present == (profile_id == case["landing"]), f"wrong landing in {profile_id}: {present}"
        return "pass", ""
    finally:
        stop_group(routed)
        stop_group(running)
        stop_home_processes(home)
        shutil.rmtree(home, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--image", required=True)
    parser.add_argument("--filter", default="")
    args = parser.parse_args()
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), HitHandler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    results = []
    unexpected = False
    try:
        for file in sorted(Path("tests/e2e/scenarios").glob("*.toml")):
            case = tomllib.loads(file.read_text(encoding="utf-8"))
            if args.filter and args.filter not in file.stem and args.filter not in case["browser"]:
                continue
            print(f"Running {case['browser']} / {case['name']}", file=sys.stderr, flush=True)
            try:
                raw, detail = exercise(case, args.binary, args.image)
            except AssertionError as error:
                raw, detail = "fail", str(error)
            except Exception as error:
                raw, detail = "error", f"harness or provisioning error: {error}"
            if case["expected"] == "xfail":
                outcome = "xfail" if raw == "fail" else "xpass" if raw == "pass" else raw
            else:
                outcome = raw
            if outcome == "error":
                outcome = "fail"
            unexpected |= outcome in ("fail", "xpass")
            results.append((case["browser"], case["name"], outcome, detail.replace("\n", " ")[:180]))
    finally:
        server.shutdown()
        server.server_close()
    print("| browser | scenario | result | detail |", flush=True)
    print("|---|---|---|---|", flush=True)
    for row in results:
        print("| " + " | ".join(row) + " |", flush=True)
    raise SystemExit(1 if unexpected or not results else 0)


if __name__ == "__main__":
    main()
