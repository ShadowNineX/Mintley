"""Exercise USB startup failures without connecting to a board."""
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("usb_smoke", Path(__file__).with_name("smoke-usb.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


class Channel:
    in_waiting = 0

    def __init__(self, *chunks):
        self.chunks = iter(chunks)
        self.writes = []

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        pass

    def read(self, size):
        return next(self.chunks, b"")

    def write(self, data):
        self.writes.append(data)


class UsbSmoke(unittest.TestCase):
    def test_scans_with_devices_or_no_results_are_both_successful(self):
        self.assertEqual(smoke.verify_ble_scan([b"No results. Run a scan."]), 0)
        self.assertEqual(smoke.verify_ble_scan([
            b" 1   -70 dBm  connectable      private device",
            b" 2   -55 dBm  advertising only another device",
        ]), 2)

    def test_scan_failure_does_not_expose_raw_output(self):
        for row in (
            b"Bluetooth LE on - ESP_FAIL",
            b"Bluetooth LE off",
            b"No final radio response yet. Check status.",
        ):
            with self.assertRaises(RuntimeError) as error:
                smoke.verify_ble_scan([row, b"private device details"])
            self.assertNotIn("private device details", str(error.exception))

    @patch("builtins.print")
    def test_station_check_requires_a_link_and_an_address_when_requested(self, output):
        for line in (b"Wi-Fi off", b"Wi-Fi on - connected - signal unavailable",
                     b"Wi-Fi off IP address 192.0.2.1"):
            smoke.verify_station(line, require_online=False)
            with self.assertRaises(RuntimeError):
                smoke.verify_station(line, require_online=True)
        smoke.verify_station(b"Wi-Fi on - IP address 192.0.2.1 - -50 dBm (3/3 bars)", require_online=True)
        self.assertNotIn("192.0.2.1", str(output.mock_calls))

    @patch("builtins.print")
    def test_invalid_station_details_stay_private(self, output):
        for address in (b"", b"invalid", b"0.0.0.0", b"127.0.0.1", b"224.0.0.1", b"255.255.255.255"):
            with self.assertRaises(RuntimeError) as error:
                smoke.verify_station(b"signal unavailable IP address " + address, require_online=True)
            if address:
                self.assertNotIn(address.decode(), str(error.exception) + str(output.mock_calls))

    def test_split_watchdog_is_reported_even_if_the_prompt_arrives(self):
        channel = Channel(b"Task watch", b"dog got triggered.\nmintley> ")
        with self.assertRaisesRegex(RuntimeError, "Watchdog warning"):
            smoke.expect(channel, smoke.PROMPT)

    def test_boot_timeout_still_exits_and_keeps_raw_response_private(self):
        channel = Channel(b"private device details", b"USB shell closed")
        with patch.object(smoke, "connect", return_value=channel), \
                patch.object(smoke.time, "monotonic", side_effect=[0, 1, 7, 7, 8]):
            with self.assertRaisesRegex(TimeoutError, "Incomplete USB response") as error:
                smoke.check("test")
        self.assertNotIn("private device details", str(error.exception))
        self.assertEqual(channel.writes, [b"~shell\r\npwd\n", b"exit\n"])

    def test_silence_is_distinct_from_an_incomplete_reply(self):
        with patch.object(smoke.time, "monotonic", side_effect=[0, 1, 7]):
            with self.assertRaisesRegex(TimeoutError, "No USB data"):
                smoke.expect(Channel(), smoke.PROMPT)
