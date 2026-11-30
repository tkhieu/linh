#!/usr/bin/env python3
"""Capture a Firefox selectable-profile SQLite fixture from a real browser run."""

import json
import os
from pathlib import Path
import shutil
import signal
import socket
import sqlite3
import subprocess
import tempfile
import time


def message(sock):
    length = b""
    while True:
        byte = sock.recv(1)
        if byte == b":":
            break
        length += byte
    remaining = int(length)
    data = b""
    while len(data) < remaining:
        data += sock.recv(remaining - len(data))
    return json.loads(data)


def command(sock, number, name, args):
    payload = json.dumps([0, number, name, args]).encode()
    sock.sendall(str(len(payload)).encode() + b":" + payload)
    response = message(sock)
    if response[2] is not None:
        raise RuntimeError(f"{name}: {response[2]}")
    return response[3]


def main():
    home = Path(tempfile.mkdtemp(prefix="linh-firefox-group-"))
    env = {**os.environ, "HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config"),
           "MOZ_DISABLE_CONTENT_SANDBOX": "1", "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS": "1"}
    browser = shutil.which("firefox")
    process = None
    try:
        subprocess.run([browser, "--headless", "-CreateProfile", "GroupSeed"], env=env,
                       check=True, timeout=20)
        root = home / ".config/mozilla/firefox"
        profile = next(root.glob("*.GroupSeed"))
        (profile / "user.js").write_text('user_pref("browser.profiles.enabled", true);\n', encoding="utf-8")
        process = subprocess.Popen([browser, "--headless", "--marionette", "-P", "GroupSeed",
                                    "about:blank"], env=env, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, start_new_session=True)
        deadline = time.monotonic() + 30
        while True:
            try:
                sock = socket.create_connection(("127.0.0.1", 2828), timeout=1)
                break
            except OSError:
                if time.monotonic() > deadline:
                    raise RuntimeError("Marionette did not start") from None
                time.sleep(0.2)
        with sock:
            sock.settimeout(20)
            print("greeting", message(sock), flush=True)
            print("session", command(sock, 1, "WebDriver:NewSession", {}), flush=True)
            print("context", command(sock, 2, "Marionette:SetContext", {"value": "chrome"}), flush=True)
            script = """
                const done = arguments[arguments.length - 1];
                const service = ChromeUtils.importESModule(
                  'resource:///modules/profiles/SelectableProfileService.sys.mjs'
                ).SelectableProfileService;
                service.createNewProfile(false, null, 'linh-e2e').then(
                  async () => {
                    const profiles = await service.getAllProfiles();
                    profiles[0].name = 'Café';
                    profiles[1].name = 'Work 🚀';
                    for (const profile of profiles) await service.updateProfile(profile);
                    done({all: (await service.getAllProfiles()).map(p => ({id:p.id,path:p.path,name:p.name}))});
                  },
                  error => done({error: String(error), stack: error.stack})
                );
            """
            result = command(sock, 3, "WebDriver:ExecuteAsyncScript", {"script": script, "args": []})
            print("created", result, flush=True)
            if "error" in result.get("value", {}):
                raise RuntimeError(result["value"]["error"])
        os.killpg(process.pid, signal.SIGTERM)
        process.wait(timeout=5)
        process = None
        db = next((root / "Profile Groups").glob("*.sqlite"))
        source_db = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        rows = source_db.execute("SELECT id, path, name FROM Profiles ORDER BY id").fetchall()
        assert [row[2] for row in rows] == ["Café", "Work 🚀"], rows
        assert "StoreID=" in (root / "profiles.ini").read_text(encoding="utf-8")
        destination = Path("tests/e2e/fixtures/firefox-group")
        destination.mkdir(parents=True, exist_ok=True)
        shutil.copy2(root / "profiles.ini", destination / "profiles.ini")
        (destination / "Profile Groups").mkdir(exist_ok=True)
        fixture_db = sqlite3.connect(destination / "Profile Groups" / db.name)
        source_db.backup(fixture_db)
        fixture_db.close()
        source_db.close()
        for raw_path in [row[1] for row in rows]:
            relative = Path(raw_path)
            if relative.is_absolute():
                relative = relative.relative_to(root)
            source = root / relative
            target = destination / relative
            target.mkdir(parents=True, exist_ok=True)
            for name in ("prefs.js", "times.json"):
                if (source / name).is_file():
                    shutil.copy2(source / name, target / name)
        (destination / "capture.json").write_text(json.dumps({
            "browser": "Firefox 161.0",
            "method": "Firefox Marionette chrome context, SelectableProfileService.createNewProfile and updateProfile",
            "profiles": [dict(id=row[0], path=row[1], name=row[2]) for row in rows],
        }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print("fixture", destination, rows, flush=True)
    finally:
        if process is not None:
            try:
                os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=5)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                os.killpg(process.pid, signal.SIGKILL)
        shutil.rmtree(home, ignore_errors=True)


if __name__ == "__main__":
    main()
