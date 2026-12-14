"""Check the direct layer boundaries and the emulator's renderer-free build."""
import json
from pathlib import Path
import subprocess
import unittest


ROOT = Path(__file__).resolve().parents[2]
PORTABLE = {"mintley-api", "mintley-core", "mintley-hal"}
ALLOWED = {
    "mintley-api": set(),
    "mintley-hal": set(),
    "mintley-core": {"mintley-api"},
    "mintley-sdk": {"mintley-api"},
    "mintley-clock": {"mintley-api"},
    "mintley-apps": {"mintley-api", "mintley-clock"},
    "mintley-services": PORTABLE,
    "mintley-shell": PORTABLE | {"mintley-apps"},
    "mintley": PORTABLE | {"mintley-apps", "mintley-shell", "mintley-services"},
    "mintley-simulator": {"mintley"},
    "mintley-esp32s3": {"mintley"},
}


def cargo(command, *args):
    return subprocess.check_output(
        ["cargo", command, "--locked", "--offline", *args], cwd=ROOT, encoding="utf-8"
    )


def packages(manifest):
    metadata = cargo("metadata", "--no-deps", "--format-version", "1", "--manifest-path", manifest)
    return {p["name"]: p for p in json.loads(metadata)["packages"]}


class Architecture(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.workspace = packages("Cargo.toml")
        cls.firmware = packages("src/firmware/Cargo.toml")

    def test_direct_layer_dependencies(self):
        # Include optional, build and target-specific edges, even when disabled
        # on this host. Cargo reports the package name for renamed dependencies.
        crates = {**self.workspace, **self.firmware}
        self.assertEqual(set(crates), set(ALLOWED))
        for name, package in crates.items():
            with self.subTest(crate=name):
                deps = {d["name"] for d in package["dependencies"] if d["kind"] != "dev"}
                self.assertFalse((deps & crates.keys()) - ALLOWED[name], "Unexpected layer dependency")
                if name in PORTABLE | {"mintley-clock", "mintley-sdk"}:
                    self.assertLessEqual(deps, ALLOWED[name])
                if name in {"mintley-apps", "mintley-services"}:
                    self.assertFalse(deps & {"slint", "slint-build", "esp-idf-sys", "minifb"})

    def test_wasm_sdk_uses_only_the_base_api(self):
        tree = cargo("tree", "-p", "mintley-sdk", "--target", "wasm32-unknown-unknown",
                     "--all-features", "--edges", "normal,build", "--prefix", "none",
                     "--format", "{p} [{f}]")
        api = [line for line in tree.splitlines() if line.startswith("mintley-api ")]
        self.assertEqual(len(api), 1)
        self.assertTrue(api[0].endswith("[]"), api[0])

    def test_renderer_only_on_board(self):
        firmware = self.firmware["mintley-esp32s3"]
        dependency = next(d for d in firmware["dependencies"] if d["name"] == "mintley")
        self.assertFalse(dependency["uses_default_features"])
        self.assertEqual(dependency["features"], [])
        self.assertNotIn("default", firmware["features"])
        self.assertIn("mintley/ui", firmware["features"]["trmnl-x"])
        tree = cargo("tree", "-p", "mintley", "--no-default-features", "--edges", "normal,build",
                     "--prefix", "none")
        linked = {line.split()[0] for line in tree.splitlines() if line.strip()}
        self.assertFalse(linked & {"mintley-shell", "slint", "slint-build", "minifb"})
