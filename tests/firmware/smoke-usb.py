"""Check repeated shell handoffs on a running X without resetting it or writing files."""
import argparse
import ipaddress
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "firmware" / "tools"))
from usb_shell import connect
from usb_install import terminal

PROMPT = b"mintley> "


def expect(port, marker, *, prompts=1):
    deadline = time.monotonic() + 6
    data = bytearray()
    while time.monotonic() < deadline:
        data.extend(port.read(max(1, min(512, port.in_waiting))))
        if b"Could not start USB shell" in data or b"Failed to create task" in data:
            raise RuntimeError("The X could not allocate the USB shell worker")
        if b"Task watchdog got triggered" in data or b"Interrupt wdt timeout" in data:
            raise RuntimeError("Watchdog warning during USB verification")
        if marker in data and data.count(PROMPT) >= prompts:
            return bytes(data)
    # Raw output may contain private device information.
    if not data:
        raise TimeoutError("No USB data arrived within six seconds")
    raise TimeoutError(f"Incomplete USB response after six seconds ({data.count(PROMPT)} prompts)")


def check(port):
    for attempt in range(3):
        with connect(port) as channel:
            # Exercise the first packet, including a pasted command. Every
            # connection must begin in /home even if the last one ended in /etc.
            channel.write(b"~shell\r\npwd\n")
            try:
                expect(channel, b"/home", prompts=2)
                channel.write(b"cd /etc\npwd\n")
                expect(channel, b"/etc\r\n", prompts=2)
                channel.write(b"\x1b[A\n")
                expect(channel, b"/etc\r\n", prompts=2)
            finally:
                channel.write(b"exit\n")
                expect(channel, b"USB shell closed", prompts=0)
        print(f"Session {attempt + 1} passed. USB input, working directory, history and exit verified.")


def verify_catalog(rows):
    if not any(row.startswith(b"trmnl [system]") for row in rows):
        raise RuntimeError("The TRMNL system app was not listed")
    clock_rows = [row.strip() for row in rows
                  if row.strip() == b"clock" or row.strip().startswith(b"clock ")]
    if clock_rows != [b"clock [system] Clock"]:
        raise RuntimeError("The catalog must list exactly one protected Clock system app")


def verify_station(status, *, require_online):
    linked = b" dBm (" in status or b"signal unavailable" in status
    print("Wi-Fi link detected." if linked else "No active Wi-Fi link reported.")
    if not linked or b"IP address " not in status:
        if require_online:
            raise RuntimeError("Expected a Wi-Fi link with a station IPv4 address")
        if linked:
            print("Station address unavailable on this connection.")
        return
    try:
        address = status.split(b"IP address ", 1)[1].split()[0]
        station = ipaddress.IPv4Address(address.decode("ascii"))
    except (ValueError, IndexError):
        raise RuntimeError("The station address was malformed") from None
    if station.is_unspecified or station.is_multicast or station.is_loopback or station.is_reserved:
        raise RuntimeError("The reported station address was not usable")
    print("Station IPv4 address verified without logging it.")


def verify_ble_scan(rows):
    results = sum(
        re.match(rb"^\s*[1-9][0-9]*\s+-?[0-9]+ dBm\s+(?:connectable|advertising only)\s+\S", row)
        is not None
        for row in rows
    )
    if not results and b"No results. Run a scan." not in rows:
        raise RuntimeError("The X did not confirm Bluetooth scan completion")
    return results


def check_ble_scan(port):
    # Never print nearby device addresses, names or signal readings.
    with terminal(port) as shell:
        count = verify_ble_scan(shell.command("bluetooth scan"))
    print(f"Bluetooth scan completed. Devices found: {count}.")


def check_services(port, *, require_online=False):
    """Inspect only known markers. Never log the catalog, network or USB output."""
    with connect(port) as channel:
        channel.write(b"~shell\n")
        try:
            expect(channel, PROMPT)
            channel.write(b"apps list\n")
            catalog = expect(channel, PROMPT).splitlines()
            verify_catalog(catalog)
            print("System app catalog available.")
            print("One native Clock system app is listed.")
            channel.write(b"wifi status\n")
            status = expect(channel, b"Wi-Fi ")
            verify_station(status, require_online=require_online)
            channel.write(b"passwd\n")
            expect(channel, b"password", prompts=0)
            channel.write(b"\x03")
            expect(channel, b"Password not changed.")
            print("Password prompt opened and cancelled without entering a password.")
        finally:
            channel.write(b"exit\n")
            expect(channel, b"USB shell closed", prompts=0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    parser.add_argument("--services", action="store_true", help="Also check the catalog, Clock, Wi-Fi status and password prompt")
    parser.add_argument("--require-online", action="store_true", help="Run service checks and require a Wi-Fi link with station IPv4")
    parser.add_argument("--ble-scan", action="store_true", help="Also verify one Bluetooth scan without connecting to any device")
    args = parser.parse_args()
    check(args.port)
    if args.services or args.require_online:
        check_services(args.port, require_online=args.require_online)
    if args.ble_scan:
        check_ble_scan(args.port)
