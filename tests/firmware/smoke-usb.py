"""Check repeated shell handoffs on a running X without resetting it or writing files."""
import argparse
from pathlib import Path
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "firmware" / "tools"))
from usb_shell import connect

PROMPT = b"mintley> "


def expect(port, marker, *, prompts=1):
    deadline = time.monotonic() + 6
    data = bytearray()
    while time.monotonic() < deadline:
        data.extend(port.read(max(1, min(512, port.in_waiting))))
        if b"Could not start USB shell" in data or b"Failed to create task" in data:
            raise RuntimeError("The X could not allocate the USB shell worker")
        if marker in data and data.count(PROMPT) >= prompts:
            return
    # Raw output may contain private device information.
    raise TimeoutError("Expected USB response did not arrive")


def check(port):
    for attempt in range(3):
        with connect(port) as channel:
            # Exercise the first packet, including a pasted command. Every
            # connection must begin in /home even if the last one ended in /etc.
            channel.write(b"~shell\r\npwd\n")
            expect(channel, b"/home", prompts=2)
            try:
                channel.write(b"cd /etc\npwd\n")
                expect(channel, b"/etc\r\n", prompts=2)
                channel.write(b"\x1b[A\n")
                expect(channel, b"/etc\r\n", prompts=2)
            finally:
                channel.write(b"exit\n")
                expect(channel, b"USB shell closed", prompts=0)
        print(f"Session {attempt + 1} passed. USB input, working directory, history and exit verified.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    check(parser.parse_args().port)
