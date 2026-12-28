"""Static distribution invariants, also runnable from source archives."""
from pathlib import Path
import configparser
import json
import re
import unittest
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
APP_ID = "com.github.maxxxbond.PentadCapture"


def desktop(path):
    parser = configparser.ConfigParser(interpolation=None)
    parser.optionxform = str
    parser.read(path)
    return parser


class PackagingTests(unittest.TestCase):
    def test_native_entry_and_renderable_icon(self):
        entry = desktop(ROOT / "share/applications" / (APP_ID + ".desktop"))
        main = entry["Desktop Entry"]
        self.assertEqual(main["Exec"], "pentad-capture %f")
        self.assertEqual(main["Icon"], APP_ID)
        self.assertEqual(main["MimeType"], "image/png;")
        modes = {entry["Desktop Action " + action]["Exec"].split()[-1]
                 for action in main["Actions"].strip(";").split(";")}
        self.assertEqual(modes, {"portal", "region", "screen", "window", "all"})
        icon = ROOT / "share/icons/hicolor/scalable/apps" / (APP_ID + ".svg")
        self.assertEqual(ET.parse(icon).getroot().tag, "{http://www.w3.org/2000/svg}svg")
        metadata = ET.parse(ROOT / "share/metainfo" / (APP_ID + ".metainfo.xml")).getroot()
        self.assertEqual(metadata.findtext("id"), APP_ID)
        self.assertEqual(metadata.findtext("launchable"), APP_ID + ".desktop")
        self.assertEqual(metadata.findtext("project_license"), "GPL-3.0-only")

    def test_flatpak_has_portal_only_permissions_and_pinned_sources(self):
        folder = ROOT / "packaging/flatpak"
        manifest = json.loads((folder / (APP_ID + ".json")).read_text())
        self.assertEqual(manifest["id"], APP_ID)
        self.assertEqual(manifest["command"], "pentad-capture")
        self.assertEqual(set(manifest["finish-args"]), {
            "--socket=wayland", "--socket=fallback-x11", "--share=ipc", "--device=dri",
            "--env=QT_QPA_PLATFORMTHEME=xdgdesktopportal"})
        for module in manifest["modules"]:
            for source in module["sources"]:
                if "url" in source:
                    self.assertTrue(source["url"].startswith("https://"))
                    self.assertRegex(source["sha256"], r"^[0-9a-f]{64}$")
            for command in module["build-commands"]:
                if "-m pip install" in command:
                    self.assertIn("--no-index", command)
                    self.assertIn("--no-deps", command)
        entry = desktop(folder / (APP_ID + ".desktop"))
        self.assertEqual(entry["Desktop Entry"]["Actions"], "Capture;")
        self.assertEqual(entry["Desktop Action Capture"]["Exec"], "pentad-capture --capture portal")

    def test_arch_uses_system_bindings_and_checksum(self):
        recipe = (ROOT / "packaging/arch/PKGBUILD.in").read_text()
        depends = re.search(r"^depends=\(([^\n]+)\)$", recipe, re.M).group(1)
        for package in ("pyside6", "python-cairo", "python-gobject", "qt6-wayland",
                        "xdg-desktop-portal", "grim", "slurp", "zbar"):
            self.assertIn("'" + package + "'", depends)
        self.assertIn("python -m build --wheel --no-isolation", recipe)
        self.assertIn('python -m installer --destdir="$pkgdir"', recipe)
        self.assertIn("sha256sums=('@SHA256@' '@VENDOR_SHA256@')", recipe)
        self.assertIn("arch=('x86_64')", recipe)
        self.assertIn("PENTAD_CAPTURE_BUILD_RUST=1", recipe)
        self.assertIn("CARGO_NET_OFFLINE=true", recipe)
        self.assertIn("PENTAD_CAPTURE_REQUIRE_NATIVE_TEST=1", recipe)
        fallback = (ROOT / "packaging/arch/PKGBUILD.fallback.in").read_text()
        self.assertIn("arch=('any')", fallback)
        self.assertIn("PENTAD_CAPTURE_BUILD_RUST=0", fallback)
        self.assertNotIn("sha256sums=('SKIP')", recipe)
