"""Open Mintley's local USB shell without pulsing the ESP reset lines."""
import argparse
import ctypes
import sys
import time

import serial
from serial.tools import list_ports, miniterm


def connect(port):
    devices = [p for p in list_ports.comports()
               if p.device == port and (p.vid, p.pid) == (0x303A, 0x1001)]
    if len(devices) != 1:
        raise serial.SerialException(f"Expected an Espressif USB serial device on {port}")
    channel = serial.Serial(port=None, baudrate=115200, timeout=0.1, write_timeout=2)
    channel.dtr = channel.rts = False
    channel.port = port
    channel.open()
    return channel


def start_shell(port):
    last = None
    while True:
        channel = None
        try:
            channel = connect(port)
            channel.write(b"~shell\n")
            response = bytearray()
            until = time.monotonic() + 5
            while time.monotonic() < until:
                response.extend(channel.read(256))
                if b"mintley> " in response:
                    return channel
            message = f"{port} opened but no shell replied. Check that the X is running Mintley."
        except serial.SerialTimeoutException:
            message = f"{port} write timed out. Reconnect USB if the X is already awake."
        except (serial.SerialException, OSError) as exc:
            message = f"{port} unavailable: {exc}"
        if channel is not None:
            channel.close()
        if message != last:
            print(message, flush=True)
            last = message
        time.sleep(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    args = parser.parse_args()
    print(f"Mintley USB on {args.port} at 115200 baud. Press Ctrl+C to cancel connection.")
    with start_shell(args.port) as channel:
        if sys.platform == "win32":
            ctypes.windll.kernel32.SetConsoleTitleW("Mintley connected on " + args.port)
        print("\nConnected. Type exit to leave the shell, then Ctrl+] to close the terminal.")
        print("mintley> ", end="", flush=True)
        terminal = miniterm.Miniterm(channel, echo=False, eol="lf", filters=["direct"])
        terminal.set_rx_encoding("UTF-8")
        terminal.set_tx_encoding("UTF-8")
        terminal.start()
        try:
            terminal.join(True)
        except KeyboardInterrupt:
            terminal.stop()
        terminal.join()


if __name__ == "__main__":
    main()
