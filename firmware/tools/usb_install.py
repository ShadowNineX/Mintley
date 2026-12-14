"""Install a local package through Mintley's trusted USB admin terminal."""
import argparse
from contextlib import contextmanager
from pathlib import Path
import re
import time

from usb_shell import connect

MAX_PACKAGE = 16 * 1024 + 160
CHUNK = 64
PROMPT = b"mintley> "


class Rejected(Exception):
    """The device rejected the package before installation."""


def identifier(value):
    if (not re.fullmatch(r"[a-z0-9-]{1,20}", value) or value.startswith("-")
            or value.endswith("-") or value in {"trmnl", "focus", "settings", "clock"}):
        raise ValueError("Invalid user app ID")
    return value.encode("ascii")


def receive(channel, marker=PROMPT):
    deadline = time.monotonic() + 15
    output = bytearray()
    while time.monotonic() < deadline and len(output) < 32768:
        output.extend(channel.read(max(1, min(512, channel.in_waiting))))
        if marker in output:
            return bytes(output).split(marker, 1)[0].splitlines()
    # Do not include raw terminal output or private device details.
    raise TimeoutError("Mintley did not acknowledge the USB command")


class Terminal:
    def __init__(self, channel):
        self.channel = channel

    def command(self, line):
        if not line.isascii() or not line.isprintable() or len(line) > 255:
            raise ValueError("Invalid command")
        self.channel.write(line.encode("ascii") + b"\n")
        return receive(self.channel)

    def catalog(self):
        rows = self.command("apps list")
        if not any(row.startswith(b"trmnl [system]") for row in rows):
            raise RuntimeError("Could not verify the app catalog")
        return {row for row in rows if re.fullmatch(rb"[a-z0-9-]{1,20}", row)}

    def install(self, app_id, package):
        name = identifier(app_id)
        if not 1 <= len(package) <= MAX_PACKAGE:
            raise ValueError("Package exceeds the device transfer limits")
        if b"Received 0" not in self.command(f"apps begin {app_id} {len(package)}"):
            raise RuntimeError("The firmware did not accept the upload")
        for index in range(0, len(package), CHUNK):
            chunk = package[index:index + CHUNK]
            rows = self.command(f"apps data {chunk.hex()}")
            if f"Received {index + len(chunk)}".encode() not in rows:
                self.command("apps cancel")
                raise RuntimeError("Unexpected upload offset")
        result = self.command("apps commit")
        if b"Invalid or unsupported app" in result:
            raise Rejected("Invalid or unsupported app")
        if b"Installed " + name not in result:
            raise RuntimeError("Installation was not confirmed")


@contextmanager
def terminal(port):
    with connect(port) as channel:
        channel.write(b"~shell\n")
        receive(channel)
        try:
            yield Terminal(channel)
        finally:
            channel.write(b"exit\n")
            receive(channel, b"USB shell closed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    parser.add_argument("app_id")
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    identifier(args.app_id)
    with args.package.open("rb") as stream:
        package = stream.read(MAX_PACKAGE + 1)
    with terminal(args.port) as client:
        client.install(args.app_id, package)
    print(f"Installed {args.app_id}.")
