"""Exercise Wi-Fi forwarding and approved BLE pairing on disposable ESP flash."""

import asyncio
from contextlib import asynccontextmanager, suppress
import logging
import os
from pathlib import Path
import re
import socket
import tempfile

from bumble import hci, smp
from bumble.controller import Controller
from bumble.core import AdvertisingData, ProtocolError
from bumble.device import Device, Peer
from bumble.gatt import GATT_DEVICE_NAME_CHARACTERISTIC
from bumble.host import Host
from bumble.link import LocalLink
from bumble.pairing import PairingConfig, PairingDelegate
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


class Console:
    def __init__(self, process):
        self.process = process

    async def send(self, command):
        self.process.stdin.write(command.encode("ascii") + b"\n")
        await self.process.stdin.drain()

    async def expect(self, pattern, description, *, timeout=20):
        try:
            async with asyncio.timeout(timeout):
                while line := await self.process.stdout.readline():
                    if match := re.fullmatch(pattern, line.strip()):
                        return match
        except TimeoutError:
            raise TimeoutError(f"Timed out waiting for {description}") from None
        raise RuntimeError(f"Firmware exited while waiting for {description}")

    async def pairing_code(self, attempt):
        match = await self.expect(
            rb"MINTLEY RADIO BLE PAIR " + str(attempt).encode() + rb" ([0-9]{6})",
            "device numeric comparison",
        )
        return int(match.group(1))

    async def pairing_end(self, attempt, *, timeout=20, without_comparison=False):
        token = str(attempt).encode()
        pattern = rb"MINTLEY RADIO BLE PAIR_END " + token
        if without_comparison:
            pattern += rb"|MINTLEY RADIO BLE PAIR " + token + rb" [0-9]{6}"
        match = await self.expect(pattern, "end of the pairing window", timeout=timeout)
        if match.group().startswith(b"MINTLEY RADIO BLE PAIR "):
            raise RuntimeError("An unexpected numeric comparison was requested")


class CompareNumbers(PairingDelegate):
    def __init__(self):
        super().__init__(io_capability=PairingDelegate.DISPLAY_OUTPUT_AND_YES_NO_INPUT)
        loop = asyncio.get_running_loop()
        self.number = loop.create_future()
        self.answer = loop.create_future()

    async def compare_numbers(self, number, digits):
        if digits != 6 or self.number.done() or not 0 <= number < 1_000_000:
            return False
        self.number.set_result(number)
        return await self.answer

    async def confirm(self, auto=False):
        # Fail the test if the stack uses Just Works instead of Numeric Comparison.
        return False

    async def get_number(self):
        return None


@asynccontextmanager
async def scan(phone):
    advertisements = asyncio.Queue(maxsize=32)

    def received(advertisement):
        if not advertisements.full():
            advertisements.put_nowait(advertisement)

    phone.on("advertisement", received)
    try:
        await phone.start_scanning()
        try:
            yield advertisements
        finally:
            await phone.stop_scanning()
    finally:
        phone.remove_listener("advertisement", received)


async def expect_hidden(phone, guest):
    async with scan(phone) as advertisements:
        # The link contains only the phone and firmware controller.
        try:
            await asyncio.wait_for(advertisements.get(), 1)
        except TimeoutError:
            if not guest.is_advertising:
                return
        raise RuntimeError("Mintley advertised outside its pairing window")


async def expect_advertisement(phone, name):
    async with scan(phone) as advertisements:
        try:
            async with asyncio.timeout(12):
                while True:
                    advertisement = await advertisements.get()
                    if (
                        advertisement.is_connectable
                        and advertisement.data.get(AdvertisingData.COMPLETE_LOCAL_NAME) == name
                    ):
                        return advertisement.address
        except TimeoutError:
            raise TimeoutError("Expected connectable Mintley advertisement was missing") from None


async def wait_for_disconnect(phone, connection):
    try:
        async with asyncio.timeout(4):
            while phone.lookup_connection(connection.handle) is not None:
                await asyncio.sleep(0.05)
    except TimeoutError:
        raise TimeoutError("Mintley did not close the unapproved link") from None


@asynccontextmanager
async def connect(phone, address):
    connection = await phone.connect(address, timeout=10)
    try:
        yield connection
    finally:
        if phone.lookup_connection(connection.handle) is not None:
            await connection.disconnect()


@asynccontextmanager
async def connect_after_security_request(phone, address):
    requested = asyncio.Event()

    def watch_security_request(connection):
        connection.once(connection.EVENT_SECURITY_REQUEST, lambda _: requested.set())

    phone.once(phone.EVENT_CONNECTION, watch_security_request)
    async with connect(phone, address) as connection:
        await asyncio.wait_for(requested.wait(), 10)
        yield connection


async def pair(
    phone, connection, console, attempt, *, accept_on_x, accept_on_phone=True, stale_attempt=None,
):
    delegate = CompareNumbers()
    phone.pairing_config_factory = lambda _: PairingConfig(
        sc=True, mitm=True, bonding=True, delegate=delegate,
        # Match the static random address used for this virtual phone's links.
        identity_address_type=PairingConfig.AddressType.RANDOM,
    )
    pending = asyncio.create_task(connection.pair())
    accepted = accept_on_x and accept_on_phone
    try:
        device_code = await console.pairing_code(attempt)
        phone_code = await asyncio.wait_for(delegate.number, 20)
        if device_code != phone_code:
            raise RuntimeError("Device and phone numeric comparison values differed")
        if accept_on_phone:
            delegate.answer.set_result(True)
        if stale_attempt is not None:
            await console.send(f"!by:{stale_attempt}:1")
            await console.send("?")
            # Wait for the console to process the stale answer before sending approval.
            await console.expect(rb"MINTLEY RESOURCES .+", "console response", timeout=4)
            done, _ = await asyncio.wait({pending}, timeout=1)
            if done or connection.is_encrypted:
                raise RuntimeError("A stale answer advanced pairing")
        await console.send(f"!by:{attempt}:{int(accept_on_x)}")
        if not accept_on_phone:
            await console.send("?")
            await console.expect(rb"MINTLEY RESOURCES .+", "console response", timeout=4)
            if pending.done() or connection.is_encrypted:
                raise RuntimeError("Pairing advanced before phone approval")
            delegate.answer.set_result(False)
        try:
            await asyncio.wait_for(asyncio.shield(pending), 12)
        except ProtocolError as error:
            expected = (
                smp.ErrorCode.NUMERIC_COMPARISON_FAILED
                if accept_on_phone else smp.ErrorCode.CONFIRM_VALUE_FAILED
            )
            if accepted or error.error_code != expected:
                raise RuntimeError("Unexpected SMP pairing failure") from None
        except asyncio.CancelledError:
            # A peripheral may disconnect after a rejected comparison.
            if accepted or not pending.cancelled() or phone.lookup_connection(connection.handle):
                raise
        else:
            if not accepted:
                raise RuntimeError("Pairing succeeded after one device declined")
        await console.pairing_end(attempt)
        if accepted:
            await console.expect(rb"MINTLEY RADIO BLE STATE connected(?: .*)?", "secure link")
            if not (connection.sc and connection.is_encrypted):
                raise RuntimeError("Secure Connections encryption was not established")
            if phone.keystore is None:
                raise RuntimeError("Phone did not initialize its in-memory bond store")
            bonds = await phone.keystore.get_all()
            if len(bonds) != 1 or bonds[0][1].ltk is None or not bonds[0][1].ltk.authenticated:
                raise RuntimeError("Phone did not retain an authenticated bond")
        else:
            await wait_for_disconnect(phone, connection)
            if connection.is_encrypted or (phone.keystore and await phone.keystore.get_all()):
                raise RuntimeError("The declined pairing left an encrypted link or bond")
    finally:
        pending.cancel()
        await asyncio.gather(pending, return_exceptions=True)


async def check_ble(phone, guest, console):
    await expect_hidden(phone, guest)
    await console.send("!ba:100")
    address = await expect_advertisement(phone, "Mintley")
    async with connect(phone, address) as connection:
        # A phone can connect during the window and then ignore the SMP request.
        started = asyncio.get_running_loop().time()
        await console.pairing_end(100, timeout=38, without_comparison=True)
        elapsed = asyncio.get_running_loop().time() - started
        await wait_for_disconnect(phone, connection)
        # NimBLE and Mintley each have a 30-second timeout for this link.
        await console.expect(
            rb"MINTLEY RADIO BLE STATE error (?:Pairing timed out|Secure pairing failed)",
            "pairing timeout",
            timeout=4,
        )
        if elapsed < 25 or connection.is_encrypted:
            raise RuntimeError(f"The unanswered link did not reach its timeout unencrypted ({elapsed:.1f} s)")
    await expect_hidden(phone, guest)

    await console.send("!ba:101")
    address = await expect_advertisement(phone, "Mintley")
    async with connect(phone, address) as connection:
        await pair(phone, connection, console, 101, accept_on_x=False)
    await expect_hidden(phone, guest)

    await console.send("!ba:108")
    address = await expect_advertisement(phone, "Mintley")
    async with connect(phone, address) as connection:
        await pair(phone, connection, console, 108, accept_on_x=True, accept_on_phone=False)
    await expect_hidden(phone, guest)

    await console.send("!ba:102")
    address = await expect_advertisement(phone, "Mintley")
    async with connect(phone, address) as connection:
        await pair(phone, connection, console, 102, accept_on_x=True, stale_attempt=101)
        peer = Peer(connection)
        async with asyncio.timeout(10):
            await peer.discover_all()
            (name,) = peer.get_characteristics_by_uuid(GATT_DEVICE_NAME_CHARACTERISTIC)
            if await name.read_value() != b"Mintley":
                raise RuntimeError("Unexpected BLE Device Name")
            await console.send("~hostname Desk Display")
            while await name.read_value() != b"Desk Display":
                await asyncio.sleep(0.1)
    await expect_hidden(phone, guest)

    await reconnect_bonded(phone, console, address, 103)
    await expect_hidden(phone, guest)

    await console.send("!ba:104")
    await expect_advertisement(phone, "Desk Display")
    await console.send("!bx:104")
    await console.pairing_end(104, without_comparison=True)
    async with asyncio.timeout(4):
        while guest.is_advertising:
            await asyncio.sleep(0.05)
    await expect_hidden(phone, guest)
    return address


async def reconnect_bonded(phone, console, address, attempt):
    await console.send(f"!ba:{attempt}")
    if await expect_advertisement(phone, "Desk Display") != address:
        raise RuntimeError("Renamed advertisement came from another device")
    async with connect_after_security_request(phone, address) as connection:
        # Bumble looks up the existing LTK and starts encryption using the controller.
        await asyncio.wait_for(connection.encrypt(), 10)
        await console.pairing_end(attempt, without_comparison=True)
        await console.expect(rb"MINTLEY RADIO BLE STATE connected(?: .*)?", "restored secure link")
        if not connection.is_encrypted:
            raise RuntimeError("The bonded phone did not restore encryption")


async def forget_pairings(phone, guest, console, address):
    await console.expect(rb"MINTLEY RADIO BLE STATE idle", "old link disconnected")
    await console.send("!bf")
    await console.expect(rb"MINTLEY RADIO BLE STATE idle Pairings cleared", "pairings cleared")
    await expect_hidden(phone, guest)

    await console.send("!ba:106")
    if await expect_advertisement(phone, "Desk Display") != address:
        raise RuntimeError("Unexpected device after forgetting pairings")
    async with connect_after_security_request(phone, address) as connection:
        # Keep the phone's old bond until Mintley proves it no longer has the key.
        try:
            await asyncio.wait_for(connection.encrypt(), 10)
        except hci.HCI_Error as error:
            if error.error_code != hci.HCI_ErrorCode.PIN_OR_KEY_MISSING_ERROR:
                raise RuntimeError("Unexpected response to the old bond") from None
        else:
            raise RuntimeError("Mintley restored the forgotten bond")
        await console.send("!bx:106")
        await console.pairing_end(106, without_comparison=True)
        await wait_for_disconnect(phone, connection)

    if phone.keystore is None:
        raise RuntimeError("Phone did not initialize its in-memory bond store")
    await phone.keystore.delete(str(address))
    await console.send("!ba:107")
    if await expect_advertisement(phone, "Desk Display") != address:
        raise RuntimeError("Unexpected device during fresh pairing")
    async with connect(phone, address) as connection:
        await pair(phone, connection, console, 107, accept_on_x=True)
    await expect_hidden(phone, guest)


@asynccontextmanager
async def emulator(link, state):
    runner = Path(__file__).resolve().parents[2] / "firmware" / "run.sh"
    with loopback_socket() as candidate:
        wifi_port = candidate.getsockname()[1]
    with loopback_socket() as sock:
        ble_port = sock.getsockname()[1]
        async with await open_tcp_server_transport_with_socket(sock) as transport:
            guest = Controller(
                "Mintley controller", host_source=transport.source, host_sink=transport.sink,
                link=link, public_address="00:11:22:33:44:55",
            )
            # Bumble 0.0.236 uses this address to route data even on public-address links.
            guest.random_address = guest.public_address
            try:
                process = await asyncio.create_subprocess_exec(
                    "bash", str(runner), "--wifi-port", str(wifi_port),
                    "--ble-hci", f"tcp:127.0.0.1:{ble_port}", "--timeout", "140s",
                    stdin=asyncio.subprocess.PIPE,
                    stdout=asyncio.subprocess.PIPE,
                    stderr=asyncio.subprocess.DEVNULL,
                    env={**os.environ, "MINTLEY_ESP_STATE": str(state)},
                )
                console = Console(process)
                try:
                    await console.expect(rb"MINTLEY READY", "firmware readiness")
                    await check_wifi(wifi_port)
                    yield guest, console
                finally:
                    if process.returncode is None:
                        with suppress(BrokenPipeError, ConnectionResetError):
                            await console.send("q")
                        try:
                            await asyncio.wait_for(process.communicate(), 5)
                        except TimeoutError:
                            process.terminate()
                            await process.wait()
                if process.returncode != 0:
                    raise RuntimeError(f"emulator exited with {process.returncode}")
            finally:
                link.remove_controller(guest)
                # Bumble's TCP transport closes its endpoints but leaves its listener registered.
                transport.server.close()
                if transport.sink.transport is not None:
                    transport.sink.transport.close()
                await transport.server.wait_closed()


async def main():
    with tempfile.TemporaryDirectory(prefix="mintley-radio-") as temp:
        state = Path(temp) / "nvs.bin"
        link = LocalLink()
        central = Controller("Test controller", link=link, public_address="AA:BB:CC:DD:EE:FF")
        phone = Device(
            name="Test phone",
            address=hci.Address("D2:BB:CC:DD:EE:FF"),
            host=Host(controller_source=central, controller_sink=central),
        )
        await phone.power_on()
        async with emulator(link, state) as (guest, console):
            address = await check_ble(phone, guest, console)
        # A fresh emulator and controller load the persisted flash. Only the phone stays on.
        async with emulator(link, state) as (guest, console):
            name = await console.expect(rb"MINTLEY HOSTNAME (Mintley|Desk Display)", "startup hostname")
            if name.group(1) != b"Desk Display":
                raise RuntimeError("The emulator restarted without the saved hostname")
            await expect_hidden(phone, guest)
            await reconnect_bonded(phone, console, address, 105)
            await expect_hidden(phone, guest)
            await forget_pairings(phone, guest, console, address)
    print("Wi-Fi forwarding, hidden BLE, pairing and rejection on both sides, bond persistence, "
          "Forget, and live rename passed.")


if __name__ == "__main__":
    # Bumble debug logs contain Numeric Comparison values and security packets.
    logging.getLogger("bumble").setLevel(logging.CRITICAL)
    asyncio.run(main())
