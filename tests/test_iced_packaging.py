import importlib.util
import pathlib
import tempfile
import unittest
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[1]
def script(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / (name + ".py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod
iced = script("prepare_iced_arch")
licenses = script("iced_licenses")


class Packaging(unittest.TestCase):
    def test_explicit_version(self):
        self.assertEqual(iced.arch_version("0.1.0-alpha.1"), "0.1.0alpha1")
        for value in ("0.1.0", "0.1.0-foo.1", "0.1.0-beta.1;exit"):
            with self.assertRaises(ValueError):
                iced.arch_version(value)

    def test_vendor_archive_reproducibility_and_contents(self):
        import os
        import tarfile
        with tempfile.TemporaryDirectory() as temp:
            path = pathlib.Path(temp)
            vendor = path / "exact-vendor"
            nested = vendor / "vendor" / "test-1.0.0"
            nested.mkdir(parents=True)
            data = nested / "data"
            data.write_text("test data")
            a, b = path / "first.tar.gz", path / "second.tar.gz"
            iced.normalized_vendor(vendor, a)
            os.utime(data, (123456, 123456))
            iced.normalized_vendor(vendor, b)
            self.assertEqual(iced.sha256(a), iced.sha256(b))
            with tarfile.open(a) as tar:
                self.assertEqual(tar.extractfile("exact-vendor/vendor/test-1.0.0/data").read(), b"test data")
                self.assertEqual(tar.getmember("exact-vendor/vendor/test-1.0.0/data").mtime, 0)
            (nested / "link").symlink_to(data)
            with self.assertRaises(ValueError):
                iced.normalized_vendor(vendor, b)

    def test_license_inventory_and_separation(self):
        with tempfile.TemporaryDirectory() as temp:
            path = pathlib.Path(temp)
            crate = path / "vendor" / "test-1.0.0"
            crate.mkdir(parents=True)
            (crate / "Cargo.toml").write_text('[package]\nname="test"\nversion="1.0.0"\nlicense="MIT"\nlicense-file="legal.txt"\n')
            (crate / "legal.txt").write_text("license")
            (crate / "NOTICE").write_text("notice")
            dest = path / "licenses"
            licenses.collect(crate.parent, dest)
            self.assertEqual((dest / crate.name / "legal.txt").read_text(), "license")
            self.assertEqual((dest / crate.name / "NOTICE").read_text(), "notice")
            self.assertIn("test 1.0.0\tMIT\tlegal.txt", (dest / "DECLARATIONS.tsv").read_text())
        packaging = ROOT / "packaging/arch"
        desktop = (packaging / "com.github.maxxxbond.PentadCaptureIced.desktop").read_text()
        self.assertIn("Exec=/usr/bin/pentad-capture-iced %f", desktop)
        # KWin 6.6 gives its screenshot service only to an entry with the full path.
        self.assertNotIn("Exec=pentad", desktop)
        self.assertIn("Icon=com.github.maxxxbond.PentadCaptureIced", desktop)
        source = (ROOT / "native/iced-editor/src/ui.rs").read_text()
        self.assertIn('APPLICATION_ID: &str = "com.github.maxxxbond.PentadCaptureIced"', source)
        self.assertIn("StartupWMClass=com.github.maxxxbond.PentadCaptureIced", desktop)
        meta = ET.parse(packaging / "com.github.maxxxbond.PentadCaptureIced.metainfo.xml").getroot()
        self.assertEqual(meta.findtext("id"), "com.github.maxxxbond.PentadCaptureIced")
        self.assertEqual(meta.findtext("provides/binary"), "pentad-capture-iced")
        recipe = (packaging / "PKGBUILD.iced.in").read_text()
        self.assertIn("pkgname=pentad-capture-iced", recipe)
        for undeclared in ("conflicts=", "replaces=", "provides="):
            self.assertNotIn(undeclared, recipe)
        self.assertNotIn("$pkgdir/usr/bin/pentad-capture\"", recipe)
