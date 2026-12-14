"""Exercise the wireless settings commands against the ESP32-S3 emulator."""

import argparse
import asyncio
from collections import deque
from contextlib import asynccontextmanager, suppress
from dataclasses import replace
import os
from pathlib import Path
import socket
import tempfile

from bumble import hci
from bumble.controller import Controller
from bumble.core import AdvertisingData
from bumble.device import Device
from bumble.host import Host
from bumble.link import LocalLink
from bumble.transport.tcp_server import open_tcp_server_transport_with_socket


SSID = b"Mintley-Sim"
DEMO_PASSPHRASES = {
    "--secure-wifi": "mintley-demo",
    "--swedish-wifi": "mintley-åÄö",
}
PEER_NAME = b"Mintley Test Sensor"


class ScanResponseController(Controller):
    scan_response: bytes | None = None

    def send_hci_packet(self, packet):
        # Bumble uses the primary advertisement data for both legacy reports.
        # Give this fixture distinct scan-response data on active discovery.
        event = hci.HCI_LE_Advertising_Report_Event
        if self.scan_response is not None and isinstance(packet, event) and len(packet.reports) == 1:
            report = packet.reports[0]
            if report.event_type == event.EventType.SCAN_RSP:
                if self.le_scan_type == 0:
                    return
                packet = event([replace(report, data=self.scan_response)])
        super().send_hci_packet(packet)


@asynccontextmanager
async def virtual_peer(port, *, name_in_scan_response=False):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", port))
        port = sock.getsockname()[1]
        async with await open_tcp_server_transport_with_socket(sock) as transport:
            link = LocalLink()
            guest = ScanResponseController(
                "Mintley controller",
                host_source=transport.source,
                host_sink=transport.sink,
                link=link,
                public_address="00:11:22:33:44:55",
            )
            # Bumble chooses the report type from controller features, including for legacy scans.
            guest.le_features &= ~hci.LeFeatureMask.LE_EXTENDED_ADVERTISING
            # Bumble routes data by this address even for a public-address peer.
            guest.random_address = guest.public_address
            controller = Controller("Sensor controller", link=link)
            device = Device(
                name=PEER_NAME.decode(),
                address=hci.Address("D2:BB:CC:DD:EE:FF"),
                host=Host(controller_source=controller, controller_sink=controller),
            )
            connected = asyncio.Event()
            disconnected = asyncio.Event()

            def on_connection(connection):
                connected.set()
                connection.on("disconnection", lambda *_: disconnected.set())

            device.on("connection", on_connection)
            await device.power_on()
            advertising_data = AdvertisingData(
                [(AdvertisingData.COMPLETE_LOCAL_NAME, PEER_NAME)]
            )
            if name_in_scan_response:
                guest.scan_response = bytes(advertising_data)
                advertising_data = AdvertisingData(
                    [(AdvertisingData.SHORTENED_LOCAL_NAME, b"Sens")]
                )
            await device.start_advertising(
                auto_restart=True,
                advertising_data=bytes(advertising_data),
                advertising_interval_min=100,
                advertising_interval_max=100,
            )
            try:
                yield port, connected, disconnected
            finally:
                await device.stop_advertising()
                transport.server.close()
                await transport.server.wait_closed()


class Console:
    def __init__(self, process):
        self.process = process
        self.recent = deque(maxlen=50)

    async def send(self, command):
        self.process.stdin.write(command.encode("ascii") + b"\n")
        await self.process.stdin.drain()

    async def wait(self, prefix, select=lambda fields: True):
        try:
            async with asyncio.timeout(25):
                while line := await self.process.stdout.readline():
                    line = line.decode(errors="replace").strip()
                    self.recent.append(line)
                    fields = line.split()
                    if fields[: len(prefix)] == prefix and select(fields):
                        return fields
        except TimeoutError as error:
            raise TimeoutError(f"Timed out waiting for {' '.join(prefix)}") from error
        raise RuntimeError(f"Firmware exited while waiting for {' '.join(prefix)}")

    async def state(self, radio, state):
        return await self.wait(["MINTLEY", "RADIO", radio, "STATE", state])

    async def keyboard(self, mode, length, locale, *, focus=None, invalid=False):
        await self.wait(
            ["MINTLEY", "KEYBOARD"],
            lambda fields: fields[3:] == [mode, str(length), str(int(invalid)), locale]
            and (focus is None or fields[2] == str(focus)),
        )


async def check_password(console, ssid, passphrase, swedish):
    await console.send(f"!wk:{ssid}")
    await console.keyboard("lower", 0, "us", focus=12)
    # Row gestures move vertically, side taps wrap only within the row.
    for move, focus in [("kr:-1", 0), ("kr:-1", 48), ("kl:-1", 54), ("kl:1", 48),
                        ("kr:1", 0), ("kr:1", 12)]:
        await console.send(f"!{move}")
        await console.keyboard("lower", 0, "us", focus=focus)
    await console.send("!ka:53")
    await console.keyboard("lower", 0, "us", focus=53, invalid=True)

    locale = "us"
    for length, character in enumerate(passphrase, 1):
        if character == "-":
            await console.send("!ka:49")
            await console.keyboard("symbols", length - 1, locale, focus=49)
            await console.send("!ka:12")
            await console.keyboard("symbols", length, locale, focus=12)
            await console.send("!ka:49")
            await console.keyboard("lower", length, locale, focus=49)
        elif character == "å":
            await console.send("!ka:22")
            await console.keyboard("lower", length, locale, focus=22)
        elif character == "Ä":
            await console.send("!ka:48")
            await console.keyboard("upper", length - 1, locale, focus=48)
            await console.send("!ka:34")
            await console.keyboard("upper", length, locale, focus=34)
            await console.send("!ka:48")
            await console.keyboard("lower", length, locale, focus=48)
        else:
            await console.send(f"!kt:{character.encode().hex()}")
            await console.keyboard("lower", length, locale)

        if swedish and length == 1:
            await console.send("!ka:54")
            locale = "sv"
            await console.keyboard("lower", length, locale, focus=54)
        if character == "å":
            await console.send("!kd")
            await console.keyboard("lower", length - 1, locale, focus=22)
            await console.send("!ka:22")
            await console.keyboard("lower", length, locale, focus=22)

    await console.send("!ka:53")
    await console.wait(["MINTLEY", "KEYBOARD", "SUBMITTED"])


async def check_settings(console, connected, disconnected, profile):
    await console.wait(["MINTLEY", "READY"])
    await console.send("?")
    stats = await console.wait(["MINTLEY", "RESOURCES"])
    ram, ram_total, psram, psram_total, free, total = map(int, stats[2:])
    assert 0 < ram <= ram_total and 0 <= psram <= psram_total and 0 < free <= total
    passphrase = DEMO_PASSPHRASES.get(profile)

    await console.send("!ws")
    await console.state("WIFI", "scanning")
    expected_security = "1" if passphrase else "0"
    wifi = await console.wait(
        ["MINTLEY", "RADIO", "WIFI", "ITEM"],
        lambda fields: (
            len(fields) == 7 and fields[4] == SSID.hex() and fields[6] == expected_security
        ),
    )
    await console.state("WIFI", "ready")
    if passphrase:
        await check_password(console, wifi[4], passphrase, profile == "--swedish-wifi")
    else:
        await console.send(f"!wc:{wifi[4]}:")
    await console.state("WIFI", "connected")
    await console.wait(["MINTLEY", "RADIO", "WIFI", "SAVED", "1"])
    await console.send("!wd")
    await console.state("WIFI", "idle")
    # A failed attempt must not replace the only working profile. The AP
    # above is the only one available in this disposable emulator.
    await console.send(f"!wc:{b'absent-network'.hex()}:")
    await console.state("WIFI", "error")

    await console.send("!bs")
    await console.state("BLE", "scanning")
    ble = await console.wait(
        ["MINTLEY", "RADIO", "BLE", "ITEM"],
        lambda fields: len(fields) == 8 and fields[6] == "1" and fields[7] == PEER_NAME.hex(),
    )
    await console.state("BLE", "ready")
    results = [line for line in console.recent if line.startswith("MINTLEY RADIO BLE ITEM ")]
    assert len(results) == 1, results
    await console.send(f"!bc:{ble[4]}")
    await console.state("BLE", "connected")
    await asyncio.wait_for(connected.wait(), 5)
    await console.send("!bd")
    await console.state("BLE", "idle")
    await asyncio.wait_for(disconnected.wait(), 5)

    # Exercise actual controller teardown and reinitialization. An off radio
    # must refuse scan requests without affecting the other radio.
    await console.send("!bp:0")
    await console.wait(["MINTLEY", "RADIO", "BLE", "POWER", "off"])
    await console.send("!bs")
    await console.wait(["MINTLEY", "RADIO", "BLE", "POWER", "off"])
    await console.send("!ws")
    await console.state("WIFI", "ready")
    await console.send("!wp:0")
    await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "off"])
    await console.send("!ws")
    await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "off"])
    await console.send("!bp:1")
    await console.wait(["MINTLEY", "RADIO", "BLE", "POWER", "on"])
    await console.send("!bs")
    await console.state("BLE", "ready")
    await console.send("!bp:0")
    await console.wait(["MINTLEY", "RADIO", "BLE", "POWER", "off"])
    await console.send("!wp:1")
    await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "on"])
    await console.state("WIFI", "connected")
    print("Both radio switches blocked scans while off. Wi-Fi reconnected when enabled.")


@asynccontextmanager
async def emulator(state, *args):
    runner = Path(__file__).resolve().parents[2] / "firmware" / "run.sh"
    log_path = state.with_suffix(".log")
    with log_path.open("wb") as log:
        process = await asyncio.create_subprocess_exec(
            "bash", str(runner), "--timeout", "100s", *args,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=log,
            env={**os.environ, "MINTLEY_ESP_STATE": str(state)},
        )
        console = Console(process)
        try:
            yield console
        except Exception:
            diagnostics = log_path.read_text(errors="replace") + "\n" + "\n".join(console.recent)
            for passphrase in DEMO_PASSPHRASES.values():
                diagnostics = diagnostics.replace(passphrase, "[redacted]")
                diagnostics = diagnostics.replace(passphrase.encode().hex(), "[redacted]")
            print(diagnostics, flush=True)
            raise
        finally:
            if process.returncode is None:
                with suppress(OSError):
                    await console.send("q")
                try:
                    await asyncio.wait_for(process.communicate(), 5)
                except TimeoutError:
                    process.terminate()
                    await process.wait()
        if process.returncode != 0:
            raise RuntimeError(f"Emulator exited with {process.returncode}")


async def run_smoke(port, connected, disconnected, profile):
    with tempfile.TemporaryDirectory(prefix="mintley-settings-") as temp:
        state = Path(temp) / "nvs.bin"
        wifi_args = [profile] if profile else []
        async with emulator(state, "--ble-hci", f"tcp:127.0.0.1:{port}", *wifi_args) as console:
            await check_settings(console, connected, disconnected, profile)
        async with emulator(state, *wifi_args) as console:
            await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "on"])
            await console.wait(["MINTLEY", "RADIO", "BLE", "POWER", "off"])
            await console.wait(["MINTLEY", "RADIO", "WIFI", "SAVED", "1"])
            await console.wait(["MINTLEY", "READY"])
            if not any(line.startswith("MINTLEY RADIO WIFI STATE connected") for line in console.recent):
                await console.state("WIFI", "connected")
            if profile == "--swedish-wifi":
                await console.send(f"!wk:{SSID.hex()}")
                await console.keyboard("lower", 0, "sv", focus=12)
                await console.send("!ka:54")
                await console.keyboard("lower", 0, "us", focus=54)
                await console.send("!kx")
                await console.wait(["MINTLEY", "KEYBOARD", "CLOSED"])
                print("Swedish layout persisted across restart with an empty password field.")
            await console.send("!wp:0")
            await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "off"])
        async with emulator(state, *wifi_args) as console:
            await console.wait(["MINTLEY", "RADIO", "WIFI", "POWER", "off"])
            await console.wait(["MINTLEY", "RADIO", "WIFI", "SAVED", "1"])
            await console.wait(["MINTLEY", "READY"])
            assert not any("WIFI STATE connecting" in line for line in console.recent)
            await console.send("!wp:1")
            await console.state("WIFI", "connected")
            await console.send("!wf")
            await console.wait(["MINTLEY", "RADIO", "WIFI", "SAVED", "0"])
        async with emulator(state, *wifi_args) as console:
            await console.wait(["MINTLEY", "RADIO", "WIFI", "SAVED", "0"])
            await console.wait(["MINTLEY", "READY"])
            await console.send("!ws")
            await console.state("WIFI", "ready")
            assert not any("WIFI STATE connected" in line for line in console.recent)
        print("RAM and storage, saved Wi-Fi, radio power and forgetting passed across restarts.")
    wifi_label = "WPA2 Wi-Fi" if profile else "Open Wi-Fi"
    if profile == "--swedish-wifi":
        wifi_label += " with UTF-8 password input"
    print(f"{wifi_label} and BLE scanning, connecting, and disconnecting passed.")


async def main(peer_port, profile):
    async with virtual_peer(peer_port or 0, name_in_scan_response=True) as (port, connected, disconnected):
        if peer_port is not None:
            print(f"{PEER_NAME.decode()} advertising via --ble-hci tcp:127.0.0.1:{port}", flush=True)
            await asyncio.Future()
        await run_smoke(port, connected, disconnected, profile)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--peer", type=int, nargs="?", const=9544, metavar="PORT",
                      help="serve the BLE test peripheral on loopback without starting the emulator")
    mode.add_argument("--secure-wifi", dest="profile", action="store_const", const="--secure-wifi",
                      help="test the simulator's WPA2 access point")
    mode.add_argument("--swedish-wifi", dest="profile", action="store_const", const="--swedish-wifi",
                      help="test Swedish keys, UTF-8 password input, and layout persistence")
    options = parser.parse_args()
    with suppress(KeyboardInterrupt):
        asyncio.run(main(options.peer, options.profile))
