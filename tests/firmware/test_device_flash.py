"""Synthetic flash only. Never opens a USB port or the personal recovery image."""
import io
from contextlib import redirect_stdout
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "firmware/tools"))
import device_flash as df


class FakeFlash:
    def __init__(self):
        self.data = bytearray(b"X" * df.SIZE)
        self.data[0] = 0xe9
        self.data[12:14] = df.S3
        self.data[df.TABLE:df.TABLE+2] = b"\xaa\x50"
        self.writes = []

    def flash_md5sum(self, offset, length):
        return df.digest(self.data[offset:offset+length])

    def erase(self, offset, length):
        self.writes.append(offset)
        self.data[offset:offset+length] = b"\xff" * length

    def write(self, segments, **kwargs):
        for offset, data in segments:
            self.writes.append(offset)
            self.data[offset:offset+len(data)] = data


class FlashTests(unittest.TestCase):
    def setUp(self):
        self.esp = FakeFlash()
        self.original = bytes(self.esp.data)
        self.enterContext(redirect_stdout(io.StringIO()))
        self.enterContext(patch.object(df.esptool, "write_flash", FakeFlash.write))
        self.enterContext(patch.object(df.esptool, "erase_region", FakeFlash.erase))
        self.images = self.enterContext(patch.object(df, "artifacts",
            return_value=(b"T" * df.SECTOR, b"A" * (2 * df.SECTOR))))

    def test_round_trip(self):
        df.install(self.esp, self.original, True)
        self.assertEqual(self.esp.writes, [df.NVS, df.FILES, df.APP, df.TABLE])
        self.assertEqual(self.esp.data[:df.TABLE], self.original[:df.TABLE])
        self.esp.data[df.FILES] = 23
        self.esp.data[df.NVS] = 42
        self.esp.writes.clear()
        self.images.return_value = (b"T" * df.SECTOR, b"B" * df.SECTOR)
        df.update(self.esp, True)
        self.assertEqual(self.esp.writes, [df.APP])
        self.assertEqual(self.esp.data[df.FILES], 23)
        self.assertEqual(self.esp.data[df.NVS], 42)
        df.restore(self.esp, self.original, True)
        self.assertEqual(self.esp.writes[-2:], [df.NVS, df.TABLE])
        self.assertEqual(self.esp.data, self.original)

    def test_dry_runs_and_mismatches_never_write(self):
        df.install(self.esp, self.original, False)
        df.restore(self.esp, self.original, False)
        with self.assertRaises(ValueError):
            df.update(self.esp, True)
        with self.assertRaises(ValueError):
            df.restore(self.esp, self.original[:-1], True)
        self.esp.data[df.NVS] ^= 1
        with self.assertRaises(ValueError):
            df.install(self.esp, self.original, True)
        with self.assertRaises(ValueError):
            df.write(self.esp, 0, bytes(df.SECTOR))
        self.assertEqual(self.esp.writes, [])

    def test_damaged_write_never_selects_new_partition_table(self):
        with patch.object(df.esptool, "write_flash", lambda *args, **kwargs: None):
            with self.assertRaisesRegex(ValueError, "verification failed"):
                df.install(self.esp, self.original, True)
        self.assertEqual(self.esp.data[df.TABLE:df.NVS], self.original[df.TABLE:df.NVS])

    def test_update_detects_unexpected_changes_outside_app_slot(self):
        self.esp.data[df.TABLE:df.NVS] = b"T" * df.SECTOR
        for offset in (df.NVS, df.FILES, df.SIZE - 1):
            with self.subTest(offset=offset):
                def corrupt(esp, segments, **kwargs):
                    FakeFlash.write(esp, segments, **kwargs)
                    esp.data[offset] ^= 1

                with patch.object(df.esptool, "write_flash", corrupt):
                    with self.assertRaisesRegex(ValueError, "outside the application slot"):
                        df.update(self.esp, True)
