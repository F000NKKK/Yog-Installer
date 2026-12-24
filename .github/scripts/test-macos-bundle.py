#!/usr/bin/env python3
"""Offline packager regression checks; real toolchain verification is a separate CI job."""
import argparse
import importlib.util
import json
import struct
import tarfile
import tempfile
import subprocess
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("macos_bundle", Path(__file__).with_name("macos-bundle.py"))
bundle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bundle)

ROOT = Path(__file__).resolve().parents[2]


class MacBundleTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.path = Path(self.temp.name)

    def tearDown(self):
        self.temp.cleanup()

    def config(self, change=None):
        data = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())
        icon = self.path / "icon.icns"
        icon.write_bytes((ROOT / "src-tauri/icons/icon.icns").read_bytes())
        data["bundle"]["icon"] = ["icon.icns"]
        if change:
            change(data)
        path = self.path / "tauri.conf.json"
        path.write_text(json.dumps(data))
        return path

    def test_release_identity_and_minimum(self):
        name, version, executable, identifier, icon, minimum = bundle.config(self.config())
        self.assertEqual(name, "Yog Installer")
        self.assertEqual(executable, "yog-installer")
        self.assertEqual(identifier, "dev.yog.installer")
        self.assertEqual(bundle.minimum_for(minimum, "x86_64"), "10.13")
        self.assertEqual(bundle.minimum_for(minimum, "arm64"), "11.0")
        self.assertTrue(icon.exists())
        self.assertRegex(version, r"^\d+\.\d+\.\d+$")

    def test_unknown_resource_and_unsafe_identity_fail_closed(self):
        for change in (
            lambda data: data["bundle"].update(resources=["extra.txt"]),
            lambda data: data["bundle"].update(macOS={"entitlements": "extra.plist"}),
            lambda data: data.update(productName="../Escape"),
            lambda data: data.update(mainBinaryName="bin/escape"),
        ):
            with self.subTest(change=change):
                with self.assertRaises(ValueError):
                    bundle.config(self.config(change))

    def test_wrong_executable_or_architecture_or_minimum_rejected(self):
        path = self.path / "bad"
        path.write_bytes(b"not an executable")
        with self.assertRaises(ValueError):
            bundle.inspect_thin(path, "arm64", "11.0")
        # Small malformed input fixtures exercise header rejection, not executable signing.
        def header(cpu, kind, platform=1, target=0x000B0000):
            return struct.pack("<8I", 0xFEEDFACF, cpu, 0, kind, 1, 24, 0, 0) + struct.pack(
                "<6I", 0x32, 24, platform, target, 0, 0)
        for payload in (
            header(bundle.TARGETS["x86_64"], 2),
            header(bundle.TARGETS["arm64"], 1),
            header(bundle.TARGETS["arm64"], 2, platform=2),
            header(bundle.TARGETS["arm64"], 2, target=0x000C0000),
        ):
            path.write_bytes(payload)
            with self.assertRaises(ValueError):
                bundle.inspect_thin(path, "arm64", "11.0")

    def test_archive_preserves_executable_and_refuses_overwrite(self):
        app = self.path / "Yog Installer.app"
        binary = app / "Contents/MacOS/yog-installer"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"archive fixture")
        binary.chmod(0o755)
        output = self.path / "archive.tar.gz"
        bundle.archive(app, output)
        with tarfile.open(output, "r:gz") as stream:
            entry = stream.getmember("Yog Installer.app/Contents/MacOS/yog-installer")
            self.assertEqual(entry.mode & 0o777, 0o755)
        with self.assertRaises(FileExistsError):
            bundle.archive(app, output)


def verify_tamper_rejected(archive, lipo):
    """Run exclusively against the actual signed fixture/application archive."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        with tarfile.open(archive, "r:gz") as stream:
            stream.extractall(root, filter="data")
        app = root / "Yog Installer.app" / "Contents"
        info = (app / "Info.plist").read_bytes()
        resources = (app / "_CodeSignature/CodeResources").read_bytes()
        binary = app / "MacOS/yog-installer"
        for arch in bundle.TARGETS:
            thin = root / arch
            subprocess.run([lipo, str(binary), "-thin", arch, "-output", str(thin)], check=True)
            bundle.verify_adhoc(thin, info, resources, entitlements=None, hardened=True)
            for changed_info, changed_resources in ((info + b" ", resources), (info, resources + b" ")):
                try:
                    bundle.verify_adhoc(thin, changed_info, changed_resources, entitlements=None)
                except ValueError:
                    pass
                else:
                    raise AssertionError(f"{arch}: tampered metadata was accepted")
            original = thin.read_bytes()
            # Change a signed code byte (without mutating Mach-O load headers).
            changed = bytearray(original)
            changed[4095] ^= 1
            thin.write_bytes(changed)
            try:
                bundle.verify_adhoc(thin, info, resources, entitlements=None)
            except ValueError:
                pass
            else:
                raise AssertionError(f"{arch}: tampered executable was accepted")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path)
    parser.add_argument("--lipo", default="llvm-lipo")
    args = parser.parse_args()
    result = unittest.main(argv=[__file__], exit=False)
    if not result.result.wasSuccessful():
        raise SystemExit(1)
    if args.archive:
        verify_tamper_rejected(args.archive, args.lipo)
        print("Both signed architectures rejected tampered code, plist and resource seals.")
