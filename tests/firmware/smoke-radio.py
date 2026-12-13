"""Verify loopback TCP forwarding and BLE GATT against the built ESP32-S3 image."""

import asyncio
import os
from pathlib import Path
import socket
import tempfile

from bumble.controller import Controller
from bumble.core import AdvertisingData
from bumble.device import Device, Peer
from bumble.gatt import GATT_DEVICE_NAME_CHARACTERISTIC
from bumble.host import Host
from bumble.link import LocalLink
from bumble.transport.tcp_server import open_tcp_server_transport_with_socket


def loopback_socket():
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    return sock


async def check_wifi(port):
    deadline = asyncio.get_running_loop().time() + 40
    while True:
        try:
            async with asyncio.timeout(2):
                reader, writer = await asyncio.open_connection("127.0.0.1", port)
                try:
                    writer.write(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    await writer.drain()
                    response = await reader.read()
                finally:
                    writer.close()
                if response.startswith(b"HTTP/1.1 200 OK") and response.endswith(b"\r\n\r\nMintley\n"):
                    return
        except (OSError, TimeoutError):
            pass
        if asyncio.get_running_loop().time() >= deadline:
            raise TimeoutError("did not receive Mintley's HTTP response through Wi-Fi")
        await asyncio.sleep(0.25)


async def check_ble(phone, discovered):
    address = await asyncio.wait_for(discovered, 40)
    await phone.stop_scanning()
    connection = await phone.connect(address, timeout=10)
    try:
        peer = Peer(connection)
        async with asyncio.timeout(10):
            await peer.discover_all()
            (name,) = peer.get_characteristics_by_uuid(GATT_DEVICE_NAME_CHARACTERISTIC)
            if await name.read_value() != b"Mintley":
                raise RuntimeError("unexpected BLE Device Name")
    finally:
        await connection.disconnect()


async def main():
    with loopback_socket() as candidate:
        wifi_port = candidate.getsockname()[1]
    with loopback_socket() as sock, tempfile.TemporaryDirectory(prefix="mintley-radio-") as temp:
        runner = Path(__file__).resolve().parents[2] / "firmware" / "run.sh"
        log_path = Path(temp) / "emulator.log"
        ble_port = sock.getsockname()[1]
        async with await open_tcp_server_transport_with_socket(sock) as transport:
            link = LocalLink()
            guest = Controller(
                "Mintley controller", host_source=transport.source, host_sink=transport.sink,
                link=link, public_address="00:11:22:33:44:55",
            )
            # Bumble 0.0.236 uses this address to route data even on public-address links.
            guest.random_address = guest.public_address
            central = Controller("Test controller", link=link, public_address="AA:BB:CC:DD:EE:FF")
            phone = Device(name="Test phone", host=Host(controller_source=central, controller_sink=central))
            await phone.power_on()
            discovered = asyncio.get_running_loop().create_future()

            def on_advertisement(advertisement):
                name = advertisement.data.get(AdvertisingData.COMPLETE_LOCAL_NAME)
                if name == "Mintley" and not discovered.done():
                    discovered.set_result(advertisement.address)

            phone.on("advertisement", on_advertisement)
            await phone.start_scanning()
            with log_path.open("wb") as log:
                emulator = await asyncio.create_subprocess_exec(
                    "bash", str(runner), "--wifi-port", str(wifi_port),
                    "--ble-hci", f"tcp:127.0.0.1:{ble_port}", "--timeout", "70s",
                    stdin=asyncio.subprocess.PIPE, stdout=log, stderr=log,
                    env={**os.environ, "MINTLEY_ESP_STATE": str(Path(temp) / "nvs.bin")},
                )
                try:
                    await asyncio.gather(check_wifi(wifi_port), check_ble(phone, discovered))
                except Exception:
                    print(log_path.read_text(errors="replace"), flush=True)
                    raise
                finally:
                    if emulator.returncode is None:
                        emulator.stdin.write(b"q\n")
                        try:
                            await asyncio.wait_for(emulator.communicate(), 5)
                        except TimeoutError:
                            emulator.terminate()
                            await emulator.wait()
            if emulator.returncode != 0:
                raise RuntimeError(f"emulator exited with {emulator.returncode}")
    print("Wi-Fi HTTP forwarding and BLE advertising, connection, and GATT read passed.")


if __name__ == "__main__":
    asyncio.run(main())
