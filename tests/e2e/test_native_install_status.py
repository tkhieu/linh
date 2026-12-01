"""Small, host-independent checks for native E2E prerequisite classification."""

import importlib.util
import json
import os
from pathlib import Path
import plistlib
import sys
import tempfile
import types
import unittest
from unittest import mock

try:
    import psutil  # noqa: F401
except ModuleNotFoundError:
    sys.modules["psutil"] = types.ModuleType("psutil")

MODULE = Path(__file__).with_name("run-native.py")
SPEC = importlib.util.spec_from_file_location("run_native", MODULE)
native = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(native)


class NativeInstallStatusTest(unittest.TestCase):
    def test_macos_installed_bundle_anomalies_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            app = applications / "Test Browser.app"
            info = app / "Contents/Info.plist"
            case = {"browser": "test-browser"}
            mapping = ("Test Browser", "test-browser", "org.example.test", "Test", "chromium")
            with mock.patch.object(native, "MAC_APPLICATIONS", applications), \
                    mock.patch.dict(native.MAC, {"test-browser": mapping}):
                self.assertEqual(native.browser_info(case, "macos", applications,
                                                    {"HOME": directory}),
                                 (None, "application bundle unavailable"))
                info.parent.mkdir(parents=True)
                with info.open("wb") as stream:
                    plistlib.dump({"CFBundleIdentifier": "org.example.wrong"}, stream)
                with self.assertRaisesRegex(native.BrowserInstallAnomaly, "unexpected bundle ID"):
                    native.browser_info(case, "macos", applications, {"HOME": directory})
                with info.open("wb") as stream:
                    plistlib.dump({"CFBundleIdentifier": "org.example.test"}, stream)
                with self.assertRaisesRegex(native.BrowserInstallAnomaly,
                                            "browser executable unavailable"):
                    native.browser_info(case, "macos", applications, {"HOME": directory})

    def test_windows_successful_install_without_executable_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "linh-browser-installs.json").write_text(
                json.dumps({"googlechrome": {"installed": True, "chocoExit": 0}}),
                encoding="utf-8")
            paths = {"LOCALAPPDATA": str(root / "local"),
                     "APPDATA": str(root / "roaming"), "HOME": directory}
            with mock.patch.dict(os.environ,
                                 {"LOCALAPPDATA": str(root / "real-local"),
                                  "PROGRAMFILES": str(root / "program-files"),
                                  "PROGRAMFILES(X86)": str(root / "program-files-x86"),
                                  "RUNNER_TEMP": directory}):
                with self.assertRaisesRegex(native.BrowserInstallAnomaly,
                                            "installer succeeded; executable lookup path missing"):
                    native.browser_info({"browser": "chrome-stable"}, "windows", root, paths)
                (root / "linh-browser-installs.json").write_text(
                    json.dumps({"googlechrome": {"installed": False, "chocoExit": 1}}),
                    encoding="utf-8")
                info, reason = native.browser_info({"browser": "chrome-stable"},
                                                   "windows", root, paths)
                self.assertIsNone(info)
                self.assertIn("optional installers unavailable", reason)

    def test_anomaly_is_never_an_expected_failure(self):
        self.assertEqual(native.scenario_result("provision-fail", "xfail"), "fail")
        self.assertEqual(native.scenario_result("fail", "xfail"), "xfail")
        self.assertEqual(native.scenario_result("skip", "pass"), "skip")


if __name__ == "__main__":
    unittest.main()
