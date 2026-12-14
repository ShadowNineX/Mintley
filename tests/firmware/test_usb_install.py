"""Host-only checks of USB installer bounds and device acknowledgements."""
from pathlib import Path
import importlib.util
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "firmware/tools"))
import usb_install as usb

spec = importlib.util.spec_from_file_location("smoke_usb", Path(__file__).with_name("smoke-usb.py"))
smoke_usb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke_usb)


class FakeTerminal(usb.Terminal):
    def __init__(self):
        self.commands = []
        self.data = bytearray()

    def command(self, line):
        self.commands.append(line)
        if line.startswith("apps data "):
            self.data.extend(bytes.fromhex(line.split()[-1]))
        if line == "apps commit":
            return [b"Installed demo"]
        return [f"Received {len(self.data)}".encode()]


class Installer(unittest.TestCase):
    def test_catalog_requires_exactly_one_system_clock(self):
        system = [b"trmnl [system] TRMNL", b"clock [system] Clock"]
        smoke_usb.verify_catalog(system)
        for rows in (system[:1], system + [b"clock"], system + [b"clock [system] Clock"],
                     [b"trmnl [system] TRMNL", b"clock"]):
            with self.subTest(rows=rows), self.assertRaises(RuntimeError):
                smoke_usb.verify_catalog(rows)

    def test_exact_limit_chunks_and_feedback(self):
        client = FakeTerminal()
        image = bytes(i % 256 for i in range(usb.MAX_PACKAGE))
        client.install("demo", image)
        self.assertEqual(client.data, image)
        self.assertLessEqual(max(map(len, client.commands)), 255)
        self.assertEqual(client.commands[-1], "apps commit")

    def test_invalid_input_never_reaches_terminal(self):
        client = FakeTerminal()
        for app_id in ["", "a;exit", "a\nb", "settings", "trmnl", "focus", "clock", "A", "a" * 21, "a-"]:
            with self.assertRaises(ValueError):
                client.install(app_id, b"z")
        for size in (0, usb.MAX_PACKAGE + 1):
            with self.assertRaises(ValueError):
                client.install("demo", bytes(size))
        self.assertEqual(client.commands, [])

    def test_wrong_acknowledgement_aborts_without_commit(self):
        class WrongOffset(FakeTerminal):
            def command(self, line):
                answer = super().command(line)
                return [b"Received 7"] if line.startswith("apps data ") else answer

        client = WrongOffset()
        with self.assertRaises(RuntimeError):
            client.install("demo", b"xx")
        self.assertEqual(client.commands[-1], "apps cancel")
        self.assertNotIn("apps commit", client.commands)
