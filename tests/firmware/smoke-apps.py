"""Exercise Wasm installation, fault isolation, and persistence on the ESP emulator."""

import argparse
import asyncio
from collections import deque
from contextlib import asynccontextmanager, suppress
import gzip
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import struct
import tempfile


PREFIX = "MINTLEY APP "
RUNNER = Path(__file__).resolve().parents[2] / "firmware" / "run.sh"


def firmware_image():
    output = Path(os.environ.get("MINTLEY_FIRMWARE_OUTPUT") or RUNNER.parents[1] / "target")
    return output / "esp32s3" / "mintley.bin"


def leb(value):
    encoded = bytearray()
    while value >= 0x80:
        encoded.append((value & 0x7F) | 0x80)
        value >>= 7
    encoded.append(value)
    return bytes(encoded)


def section(section_id, payload):
    return bytes([section_id]) + leb(len(payload)) + payload


def module(instructions, *, memory=False):
    export = b"mintley_main"
    body = b"\x00" + instructions + b"\x0b"  # No locals. End function.
    return (
        b"\x00asm\x01\x00\x00\x00"
        + section(1, b"\x01\x60\x00\x01\x7f")  # Type () -> i32.
        + section(3, b"\x01\x00")  # One function using type 0.
        + (section(5, b"\x01\x01\x01\x01") if memory else b"")  # One page, explicit max.
        + section(7, b"\x01" + leb(len(export)) + export + b"\x00\x00")
        + section(10, b"\x01" + leb(len(body)) + body)
    )


def notifying_module(message):
    export = b"mintley_main"
    body = b"\x00\x41\x00\x41" + leb(len(message)) + b"\x10\x00\x1a\x41\x2a\x0b"
    return (
        b"\x00asm\x01\x00\x00\x00"
        + section(1, b"\x02\x60\x00\x01\x7f\x60\x02\x7f\x7f\x01\x7f")
        + section(2, b"\x01\x07mintley\x06notify\x00\x01")
        + section(3, b"\x01\x00")
        + section(5, b"\x01\x01\x01\x01")
        + section(7, b"\x01" + leb(len(export)) + export + b"\x00\x01")
        + section(10, b"\x01" + leb(len(body)) + body)
        + section(11, b"\x01\x00\x41\x00\x0b" + leb(len(message)) + message)
    )


def time_probe():
    """Test-only guest: show local time and request next-minute refresh."""
    # Store HH:MM as ASCII in guest memory. Function 0 is local_minutes;
    # function 1 is show. Each digit computes from minutes since midnight.
    def digit(offset, operations):
        return (b"\x41" + bytes([offset]) + b"\x41\x30\x10\x00"
                + operations + b"\x6a\x3a\x00\x00")

    div60 = b"\x41\x3c\x6e"
    rem60 = b"\x41\x3c\x70"
    div10 = b"\x41\x0a\x6e"
    rem10 = b"\x41\x0a\x70"
    instructions = (digit(0, div60 + div10) + digit(1, div60 + rem10)
                    + digit(3, rem60 + div10) + digit(4, rem10)
                    + b"\x41\x00\x41\x05\x41\x08\x41\x0a\x10\x01\x1a\x41\x00")
    body = b"\x00" + instructions + b"\x0b"
    export = b"mintley_main"
    memory = b"00:00\0\0\0Local time"
    return (b"\0asm\x01\0\0\0"
            + section(1, b"\x02\x60\x00\x01\x7f\x60\x04\x7f\x7f\x7f\x7f\x01\x7f")
            + section(2, b"\x02\x07mintley\x0dlocal_minutes\x00\x00"
                         b"\x07mintley\x04show\x00\x01")
            + section(3, b"\x01\x00")
            + section(5, b"\x01\x01\x01\x01")
            + section(7, b"\x02" + leb(len(export)) + export + b"\x00\x02"
                         + b"\x06memory\x02\x00")
            + section(10, b"\x01" + leb(len(body)) + body)
            + section(11, b"\x01\x00\x41\x00\x0b" + leb(len(memory)) + memory))


def development_package(app_id, image, permissions, *, version=1):
    app = app_id.encode("ascii")
    assert 0 < len(app) <= 20
    return (b"MINTDEV1" + app.ljust(20, b"\0")
            + struct.pack("<QHHI", version, permissions, 0, len(image)) + image)


TOAST = b"Saved offline"
FIXTURES = {
    "healthy": module(b"\x01" * 32 + b"\x41\x2a"),  # Nops force two transfer chunks.
    "trap": module(b"\x00"),  # unreachable
    "budget": module(b"\x03\x40\x0c\x00\x0b\x41\x00"),  # Loop, branch to self.
    "memory": module(b"\x41\x80\x80\x04\x28\x02\x00", memory=True),  # Load at byte 65536.
    "toast": notifying_module(TOAST),
    "probe": time_probe(),
}


class Console:
    def __init__(self, process):
        self.process = process
        self.recent = deque(maxlen=50)

    async def send(self, command):
        self.process.stdin.write(command.encode("ascii") + b"\n")
        await self.process.stdin.drain()

    def observe(self, line):
        self.recent.append(line)

    async def expect(self, expected, *, prefix=False, timeout=15):
        try:
            async with asyncio.timeout(timeout):
                while line := await self.process.stdout.readline():
                    line = line.decode(errors="replace").strip()
                    self.observe(line)
                    if line == expected or (prefix and line.startswith(expected + " ")):
                        return line
        except TimeoutError as error:
            raise TimeoutError(f"Timed out waiting for {expected}") from error
        raise RuntimeError(f"Firmware exited while waiting for {expected}")

    async def command(self, command, response):
        await self.send(command)
        await self.expect(PREFIX + response)

    async def heap(self, label=None):
        await self.send("~heap")
        fields = (await self.expect("MINTLEY HEAP", prefix=True)).split()
        values = tuple(map(int, fields[2:]))
        total, free, minimum, external, available, low = values
        assert 0 < minimum <= free <= total and 0 <= low <= available <= external
        if label:
            print("Heap", label, *values, flush=True)
        return values

    async def install(self, app_id, package, expected="INSTALLED", *, closes=None):
        await self.command(f"~begin {app_id} {len(package)}", "RECEIVED 0")
        for offset in range(0, len(package), 64):
            chunk = package[offset : offset + 64]
            await self.command(f"~data {chunk.hex()}", f"RECEIVED {offset + len(chunk)}")
        await self.send("~commit")
        if closes is not None:
            await self.expect(f"MINTLEY GUEST {closes} MINTLEY APP CLOSED")
        await self.expect(PREFIX + expected)

    async def run(self, app_id, result):
        await self.command(f"~run {app_id}", "RUNNING")
        await self.expect(PREFIX + result)

    async def allow(self, app_id, permission, choice="always", *, scope=None):
        line = await self.expect("MINTLEY PERMISSION", prefix=True)
        fields = line.split()
        expected = [app_id, str(permission)]
        if scope is not None:
            expected.append(str(scope))
        assert fields[3:] == expected, line
        assert int(fields[2]) > 0
        await self.send(f"~answer {fields[2]} {choice}")

    async def catalog(self, *app_ids, request=True):
        if request:
            await self.send("~catalog")
        await self.expect(PREFIX + f"CATALOG {len(app_ids)}")
        for app_id in sorted(app_ids):
            await self.expect(PREFIX + f"ENTRY {app_id}")
        await self.expect(PREFIX + "END")


@asynccontextmanager
async def emulator(state, name, *options, timeout="120s", console_type=Console):
    log_path = state.parent / f"{name}.log"
    with log_path.open("wb") as log:
        process = await asyncio.create_subprocess_exec(
            "bash", str(RUNNER), "--timeout", timeout, *options,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=log,
            env={**os.environ, "MINTLEY_ESP_STATE": str(state)},
            start_new_session=True,
        )
        console = console_type(process)
        try:
            await console.expect("MINTLEY READY")
            yield console
            await console.send("q")
            await console.expect("MINTLEY EXIT")
            await asyncio.wait_for(process.communicate(), 5)
            if process.returncode != 0:
                raise RuntimeError(f"Emulator exited with {process.returncode}")
        except Exception:
            print(log_path.read_text(errors="replace"), end="")
            print("\n".join(console.recent), flush=True)
            raise
        finally:
            if process.returncode is None:
                with suppress(ProcessLookupError):
                    os.killpg(process.pid, signal.SIGTERM)
                try:
                    await asyncio.wait_for(process.communicate(), 5)
                except TimeoutError:
                    with suppress(ProcessLookupError):
                        os.killpg(process.pid, signal.SIGKILL)
                    await process.communicate()


def image_digest():
    with firmware_image().open("rb") as image:
        return hashlib.file_digest(image, "sha256").hexdigest()


async def smoke(sdk_example=None):
    original_digest = image_digest()
    try:
        with tempfile.TemporaryDirectory(prefix="mintley-apps-") as temp:
            state = Path(temp) / "nvs.bin"
            async with emulator(state, "install") as console:
                scoped_guest = "MINTLEY GUEST_LAUNCH 1" in console.recent
                await console.catalog(request=False)
                # The native Clock ID cannot be used for a guest transfer.
                await console.command("~begin clock 1", "REJECTED transfer")
                await console.install("demo", gzip.compress(FIXTURES["healthy"], mtime=0))
                # Reject corrupt and oversized replacements without losing the last commit.
                await console.install("demo", gzip.compress(FIXTURES["trap"])[:-1], "REJECTED invalid")
                await console.install("demo", gzip.compress(bytes(16 * 1024 + 1)), "REJECTED invalid")
                for builtin in ("settings", "focus", "trmnl", "clock"):
                    await console.command(f"~uninstall {builtin}", "REJECTED protected")
                await console.run("demo", "RESULT 42")

                # Cancelling an unfinished replacement keeps the installed app intact.
                await console.command(f"~begin demo {len(FIXTURES['trap'])}", "RECEIVED 0")
                await console.command("~data 0061736d", "RECEIVED 4")
                await console.command("~cancel", "CANCELED")
                await console.run("demo", "RESULT 42")

                for fault in ("trap", "budget", "memory"):
                    await console.install("demo", FIXTURES[fault])
                    await console.run("demo", f"FAULT {fault}")
                    await console.send("1")
                    await console.expect("MINTLEY FRAME RUNNING", prefix=True)
                    await console.send("3")
                    await console.expect("MINTLEY FRAME READY")
                await console.install("demo", development_package("demo", FIXTURES["toast"], 1 << 2))
                await console.command("~run demo", "RUNNING")
                await console.allow("demo", 2)
                await console.expect(f"MINTLEY TOAST {TOAST.hex()}")
                await console.expect("MINTLEY APP RESULT 42")
                if sdk_example:
                    await console.install("demo", development_package("demo", sdk_example.read_bytes(), 1 << 2))
                    await console.command("~run demo", "RUNNING")
                    title = b"Notes".hex()
                    body = b"Ready to work offline.\nUse the touchbar to return Home.".hex()
                    page = f"MINTLEY PAGE {title} {body}"
                    await console.expect(page)
                    result = "MINTLEY APP RESULT 0"
                    if scoped_guest:
                        # Reopen while Notes is still waiting for its first answer.
                        await console.expect("MINTLEY PERMISSION", prefix=True)
                        await console.command("~close", "CLOSED")
                        await console.send("~launch demo 1")
                        await console.expect("MINTLEY GUEST demo 1 MINTLEY APP RUNNING")
                        await console.expect(f"MINTLEY GUEST demo 1 {page}")
                        prompt = await console.expect("MINTLEY PERMISSION", prefix=True)
                        await console.send("s")
                        await console.expect("MINTLEY POWER ASLEEP")
                        await console.expect(f"MINTLEY DISMISS_PERMISSION {prompt.split()[2]}")
                        await console.send("s")
                        await console.expect("MINTLEY POWER AWAKE")
                        await console.send("~visible demo")
                        result = "MINTLEY GUEST demo 1 MINTLEY APP RESULT 0"
                    await console.allow("demo", 2)
                    await console.expect(f"MINTLEY TOAST {b'Notes ready'.hex()}")
                    await console.expect(result)
                    if scoped_guest:
                        await console.command("~close", "CLOSED")
                        await console.send("~launch demo 2")
                        await console.expect("MINTLEY GUEST demo 2 MINTLEY APP RUNNING")
                        await console.expect(f"MINTLEY GUEST demo 2 {page}")
                        await console.expect("MINTLEY GUEST demo 2 MINTLEY APP RESULT 0")
                app_ids = [f"app-{number:02}" for number in range(12)]
                previous = "demo 2" if sdk_example and scoped_guest else None
                await console.install("demo", FIXTURES["healthy"], closes=previous)
                for app_id in app_ids:
                    await console.install(app_id, FIXTURES["healthy"])
                await console.catalog("demo", *app_ids, request=False)
                await console.command("~uninstall clock", "REJECTED protected")

            async with emulator(state, "restart") as console:
                await console.catalog("demo", *app_ids, request=False)
                await console.run("app-11", "RESULT 42")
                await console.command("~uninstall demo", "REMOVED")

            async with emulator(state, "removed") as console:
                await console.catalog(*app_ids, request=False)
                await console.run("app-11", "RESULT 42")
                await console.command("~run demo", "RUNNING")
                await console.expect(PREFIX + "REJECTED unavailable")
    finally:
        if image_digest() != original_digest:
            raise RuntimeError("The base emulator image changed during the smoke test")

    print("Wasm install, notifications, fault isolation, system protection, and multi-app flash persistence passed.")
    if sdk_example:
        print("Rust SDK example submitted its page and toast through the ESP32-S3 app host.")
        if scoped_guest:
            print("Tagged Notes resumed after reopening and standby, and closed on replacement.")


async def client(*args, data=None, code=0):
    process = await asyncio.create_subprocess_exec(
        *args,
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    try:
        output, error = await asyncio.wait_for(process.communicate(data), 20)
    except TimeoutError:
        process.kill()
        await process.wait()
        raise
    if process.returncode != code:
        raise RuntimeError(f"{args[0]} returned {process.returncode}: {error.decode(errors='replace')}")
    return output


@asynccontextmanager
async def package_server(package):
    async def serve(reader, writer):
        try:
            request = await reader.readline()
            while await reader.readline() not in (b"\r\n", b""):
                pass
            if request.startswith((b"GET /probe.wasm ", b"GET /probe.wasm.gz ")):
                body = gzip.compress(package, mtime=0) if b".gz " in request else package
                writer.write(f"HTTP/1.1 200 OK\r\nContent-Length: {len(body)}\r\n".encode())
                writer.write(b"Connection: close\r\n\r\n" + body)
            else:
                writer.write(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            await writer.drain()
        finally:
            writer.close()
            await writer.wait_closed()

    server = await asyncio.start_server(serve, "127.0.0.1", 0)
    async with server:
        yield server.sockets[0].getsockname()[1]


async def probe_minute(console, *, timeout=15):
    line = await console.expect("MINTLEY PAGE", prefix=True, timeout=timeout)
    _, _, title, body = line.split()
    assert bytes.fromhex(body) == b"Local time"
    hour, minute = bytes.fromhex(title).decode("ascii").split(":")
    assert len(hour) == len(minute) == 2 and int(hour) < 24 and int(minute) < 60
    await console.expect(PREFIX + "RESULT 0")
    return int(hour) * 60 + int(minute)


async def smoke_ssh():
    probe_package = FIXTURES["probe"]
    with tempfile.TemporaryDirectory(prefix="mintley-ssh-") as temp:
        root = Path(temp)
        state = root / "nvs.bin"
        key = root / "test_key"
        wrong_key = root / "wrong_key"
        known_hosts = root / "known_hosts"
        for path in (key, wrong_key):
            await client("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(path))
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = str(sock.getsockname()[1])
        common = (
            "-F", "/dev/null", "-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes",
            "-o", "IdentityAgent=none", "-o", "ConnectTimeout=12",
            "-o", "StrictHostKeyChecking=accept-new", "-o", "GlobalKnownHostsFile=/dev/null",
            "-o", f"UserKnownHostsFile={known_hosts}",
        )
        address = "mintley@127.0.0.1"

        async def ssh(line, *, identity=key, code=0):
            return await client("ssh", *common, "-p", port, "-i", str(identity), address, line, code=code)

        async def ready(console):
            await console.expect("MINTLEY SSH READY 22")
            if not any("MINTLEY RADIO WIFI STATE connected" in line for line in console.recent):
                await console.expect("MINTLEY RADIO WIFI STATE connected", prefix=True)

        async with emulator(state, "ssh", "--ssh-port", port, "--ssh-key", f"{key}.pub") as console:
            await ready(console)
            await ssh("apps list", identity=wrong_key, code=255)
            assert (await ssh("pwd")).strip() == b"/home"
            assert (await ssh("cd /; pwd")).strip() == b"/"
            assert (await ssh("/bin/cd /etc; /bin/pwd")).strip() == b"/etc"
            assert b"ls [-" in await ssh("help ls")
            assert b"reboot [bootloader]" in await ssh("help reboot")
            assert await ssh("clear") == b"\x1b[H\x1b[2J\x1b[3J"
            assert await ssh("/bin/clear -x") == b"\x1b[H\x1b[2J"
            assert b"+0000 (system)" in await ssh("date -u")
            assert b"(system)" in await ssh("/bin/date")
            assert b"Usage: reboot" in await ssh("reboot invalid", code=2)
            assert b"physical TRMNL X" in await ssh("reboot bootloader", code=1)
            assert b"invalid option" in await ssh("ls -z", code=2)
            await ssh("echo test > .hidden; cp .hidden visible")
            assert b".hidden" not in await ssh("ls")
            listing = (await ssh("ls -lah")).splitlines()
            assert [line.split()[-1] for line in listing][:3] == [b".", b"..", b".hidden"]
            assert any(line.startswith(b"-rw") and line.endswith(b" visible") for line in listing)
            assert (await ssh("/bin/ls -A")).splitlines() == [b".hidden", b"trmnl", b"visible"]
            assert b"clear" in await ssh("ls -l -a -h /bin")
            assert b"-r-x" in await ssh("ls -ld /bin/clear")
            await ssh("ls -a > listing; cat listing")
            assert b".hidden" in await ssh("cat listing")
            assert (await ssh("ls -- /etc/keyboard")).strip() == b"/etc/keyboard"
            assert b"ID=mintley" in await ssh("/bin/cat /etc/os-release")
            assert b"clock" not in await ssh("ls /usr/bin")
            assert b"cat" in await ssh("ls /bin")
            await ssh("echo sv > /etc/keyboard")
            assert (await ssh("cat /etc/keyboard")).strip() == b"sv"
            await ssh("echo denied > /bin/cat", code=2)
            assert b"built-in" in await ssh("cat /bin/cat")
            assert b"settings [system] Settings" in await ssh("apps list")
            assert b"clock [system] Clock" in (await ssh("apps list")).splitlines()
            assert b"System apps cannot be removed" in await ssh("apps remove settings", code=1)
            assert b"System apps cannot be removed" in await ssh("apps remove clock", code=1)
            async with package_server(probe_package) as http_port:
                install = f"apps install-url probe http://localhost:{http_port}/probe.wasm"
                assert b"Could not download" in await ssh(install, code=1)
                assert b"Invalid" in await ssh(f"apps install-url clock http://localhost:{http_port}/probe.wasm", code=1)
            await ssh("mkdir drafts; cd drafts; printf 'hello' | cat > note.txt")
            assert await ssh("cat drafts/note.txt") == b"hello"
            terminal = await client(
                "ssh", *common, "-tt", "-p", port, "-i", str(key), address,
                data=b'clear\necho "live\x0c terminal"\nexit\n',
            )
            assert b"live terminal" in terminal.splitlines()
            assert b"\x1b[H\x1b[2J\x1b[3Jmintley> " in terminal
            assert b'\x1b[H\x1b[2Jmintley> echo "live' in terminal

            fixture = root / "hello.wasm"
            downloaded = root / "returned.wasm"
            fixture.write_bytes(FIXTURES["healthy"])
            await client(
                "sftp", *common, "-P", port, "-i", str(key), "-b", "-", address,
                data=f"put {fixture} hello.wasm\nget /home/hello.wasm {downloaded}\nls /bin\nls /etc\nls /var\n".encode(),
            )
            assert downloaded.read_bytes() == FIXTURES["healthy"]
            assert b"Invalid" in await ssh("apps install clock hello.wasm", code=1)
            await client(
                "sftp", *common, "-P", port, "-i", str(key), "-b", "-", address,
                data=f"put {fixture} /bin/cat\n".encode(), code=1,
            )
            assert b"built-in" in await ssh("cat /bin/cat")
            assert b"Installed hello" in await ssh("apps install hello hello.wasm")
            await console.catalog("hello", request=False)
            assert b"App returned 42" in await ssh("apps run hello")
            assert b"App returned 42" in await ssh("/usr/bin/hello")
            assert b"App returned 42" in await ssh("hello")

        host_key = known_hosts.read_bytes()
        async with emulator(state, "ssh-restart", "--ssh-port", port, "--app-local-http") as console:
            await ready(console)
            assert b"App returned 42" in await ssh("apps run hello")
            assert (await ssh("cat /etc/keyboard")).strip() == b"sv"
            assert await ssh("cat drafts/note.txt") == b"hello"
            assert b"Removed hello" in await ssh("apps remove hello")
            assert b"hello" not in await ssh("ls /usr/bin")
            await console.catalog(request=False)
            async with package_server(probe_package) as http_port:
                install = f"apps install-url probe http://localhost:{http_port}/probe.wasm"
                assert b"Installed probe" in await ssh(install + ".gz")
                await console.catalog("probe", request=False)
                await console.command("~run probe", "RUNNING")
                minute = await probe_minute(console)
                assert await probe_minute(console, timeout=70) == (minute + 1) % 1440
                await console.command("~close", "CLOSED")
                assert b"Removed probe" in await ssh("apps remove probe")
                await console.catalog(request=False)
                assert b"Installed probe" in await ssh(install)
                await console.catalog("probe", request=False)
        async with emulator(state, "ssh-rekey", "--ssh-port", port, "--ssh-key", f"{wrong_key}.pub") as console:
            await ready(console)
            await ssh("apps list", code=255)
            contents = await ssh("apps list", identity=wrong_key)
            assert b"settings [system] Settings" in contents
            assert b"clock [system] Clock" in contents.splitlines()
            assert b"probe" in contents.splitlines()
            assert b"Restarting Mintley" in await ssh("reboot", identity=wrong_key)
            await console.expect("MINTLEY READY", timeout=15)
        assert known_hosts.read_bytes() == host_key
    print("SSH authentication, shell, SFTP, app management, and host key persistence passed.")
    print("The Wasm time probe refreshed at a minute boundary and survived download and restart.")


def small_bitmap():
    return (
        b"BM" + struct.pack("<IHHI", 66, 0, 0, 62)
        + struct.pack("<IIIHHIIIIII", 40, 2, 1, 1, 1, 0, 4, 0, 0, 2, 0)
        + bytes.fromhex("00000000ffffff0040000000")
    )


async def smoke_trmnl():
    bitmap = small_bitmap()
    alternate = bitmap[:-4] + bytes(4)
    display_requests = 0
    image_requests = 0
    received_next_frame = asyncio.Event()

    async def serve(reader, writer):
        nonlocal display_requests, image_requests
        try:
            request = await reader.readuntil(b"\r\n\r\n")
            path = request.split(b" ", 2)[1]
            assert b"access-token:" not in request.lower()
            assert b"battery-voltage:" not in request.lower()
            assert b"percent-charged:" not in request.lower()
            assert b"rssi:" not in request.lower()
            if path == b"/api/display":
                display_requests += 1
                display = {
                    "status": 0,
                    "filename": "stock-a.bmp",
                    "image_url": f"http://10.0.2.1:{http_port}/frame.bmp?stable",
                    "refresh_rate": 900,
                }
                if display_requests == 3:
                    display.update(image_url="", refresh_rate=4, action="sleep")
                elif display_requests == 4:
                    display.update(filename="stock-b.bmp", image_url=f"http://10.0.2.1:{http_port}/next.bmp")
                elif display_requests == 5:
                    display.update(refresh_rate=4)
                body = json.dumps(display).encode()
            else:
                image_requests += 1
                if path == b"/next.bmp":
                    body = bitmap
                    received_next_frame.set()
                else:
                    assert path.startswith(b"/frame.bmp?")
                    # A URL and filename can both be reused for new artwork.
                    body = alternate if display_requests == 2 else bitmap
            writer.write(f"HTTP/1.1 200 OK\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode() + body)
            await writer.drain()
        finally:
            writer.close()
            await writer.wait_closed()

    with tempfile.TemporaryDirectory(prefix="mintley-trmnl-") as temp:
        root = Path(temp)
        state = root / "nvs.bin"
        fixture = root / "screen.bmp"
        fixture.write_bytes(bitmap)
        key = root / "test_key"
        await client("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key))
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            ssh_port = str(sock.getsockname()[1])
        server = await asyncio.start_server(serve, "127.0.0.1", 0)
        http_port = server.sockets[0].getsockname()[1]
        async with server:
            async with emulator(state, "trmnl", "--ssh-port", ssh_port, "--ssh-key", f"{key}.pub") as console:
                await console.expect("MINTLEY SSH READY 22")
                await console.send("^i")
                await console.expect("MINTLEY TRMNL PREFERENCES local 900 0")
                await console.send("^foreground 1")
                await console.send("^o")
                await console.expect("MINTLEY TRMNL STATE empty")
                await console.heap("trmnl-empty")
                await client(
                    "sftp", "-F", "/dev/null", "-P", ssh_port, "-i", str(key),
                    "-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes",
                    "-o", "IdentityAgent=none", "-o", "GlobalKnownHostsFile=/dev/null",
                    "-o", "StrictHostKeyChecking=accept-new",
                    "-o", f"UserKnownHostsFile={root / 'known_hosts'}",
                    "-b", "-", "mintley@127.0.0.1",
                    data=f"put {fixture} trmnl/001.bmp\n".encode(),
                )
                await console.send("^n")
                await console.expect(f"MINTLEY TRMNL IMAGE {len(bitmap)}")
                await console.expect(f"MINTLEY TRMNL DATA {bitmap.hex()}")
                await console.expect("MINTLEY TRMNL STATE current")
                assert display_requests == 0
                await console.heap("trmnl-local")
                await console.send("^c")
                await console.send("^interval 1800")
                await console.expect("MINTLEY TRMNL PREFERENCES local 1800 0")
                await console.expect("MINTLEY TRMNL ACCOUNT saved")
                await console.send("^fullscreen 1")
                await console.expect("MINTLEY TRMNL PREFERENCES local 1800 1")
                await console.send("^rotate 270")
                await console.expect("MINTLEY TRMNL IMAGE-ROTATION 270")
                await console.send(f"^server http://10.0.2.1:{http_port}")
                await console.send("^source custom")
                await console.expect("MINTLEY TRMNL PREFERENCES custom 1800 1")
                await console.send("^o")
                await console.allow("trmnl", 1)
                await console.expect(f"MINTLEY TRMNL DATA {bitmap.hex()}")
                await console.expect("MINTLEY TRMNL STATE current")
                assert display_requests == 1
                await console.send("^n")
                await console.expect(f"MINTLEY TRMNL DATA {alternate.hex()}")
                await console.expect("MINTLEY TRMNL STATE current")
                assert (display_requests, image_requests) == (2, 2)
                await console.heap("trmnl-online")
                await console.send("^status")
                await console.expect("MINTLEY TRMNL STATUS custom current updated", prefix=True)
                await console.send("^n")
                await console.expect("MINTLEY TRMNL STATE current")
                assert (display_requests, image_requests) == (3, 2)
                await console.send("^background 1")
                await console.allow("trmnl", 6)
                await console.expect("MINTLEY TRMNL BACKGROUND 1")
                await console.send("^c")
                await console.send("^foreground 0")
                await console.send("s")
                await console.expect("MINTLEY POWER ASLEEP")
                # The check-in is due during sleep. It should run after wake with the viewer closed.
                await asyncio.sleep(5)
                assert (display_requests, image_requests) == (3, 2)
                await console.send("s")
                await console.expect("MINTLEY POWER AWAKE")
                await asyncio.wait_for(received_next_frame.wait(), timeout=12)
                await console.send("^foreground 1")
                await console.send("^resume")
                await console.expect(f"MINTLEY TRMNL DATA {bitmap.hex()}")
                await console.expect("MINTLEY TRMNL STATE current")
                assert (display_requests, image_requests) == (4, 3)
                # Same bytes on the next check-in do not redraw a second time.
                console.recent.clear()
                await console.send("^n")
                await console.expect("MINTLEY TRMNL STATE current")
                await console.send("^status")
                await console.expect("MINTLEY TRMNL STATUS custom current unchanged", prefix=True)
                assert not any(line.startswith("MINTLEY TRMNL IMAGE ") for line in console.recent)
                assert (display_requests, image_requests) == (5, 4)
                await console.send("^background 0")
                await console.expect("MINTLEY TRMNL BACKGROUND 0")
                await console.send("^c")
                await console.send("^foreground 0")
                # The same four-second deadline that refreshed behind Home
                # above must now pass without another display request.
                await asyncio.sleep(5)
                await console.heap("trmnl-closed")
                assert (display_requests, image_requests) == (5, 4)
            async with emulator(state, "trmnl-offline") as console:
                await console.send("^foreground 1")
                await console.send("^o")
                await console.expect("MINTLEY TRMNL PREFERENCES custom 1800 1")
                await console.expect("MINTLEY TRMNL STATE offline")
                await console.send("^source cloud")
                await console.expect("MINTLEY TRMNL PREFERENCES cloud 1800 1")
                await console.send("^identity")
                await console.expect("MINTLEY TRMNL PAIRING ready - -")
                # Changing the playback target cancels the exact suspended
                # operation. A late reply cannot grant access or resume it.
                await console.send("^pair")
                previous = (await console.expect("MINTLEY PERMISSION", prefix=True)).split()
                assert previous[3:] == ["trmnl", "0"]
                await console.send("^source local")
                await console.expect(f"MINTLEY DISMISS_PERMISSION {previous[2]}")
                await console.expect("MINTLEY TRMNL PREFERENCES local 1800 1")
                await console.send(f"~answer {previous[2]} always")
                await console.send("^source cloud")
                await console.expect("MINTLEY TRMNL PREFERENCES cloud 1800 1")
                await console.send("^pair")
                await console.allow("trmnl", 0)
                old = (await console.expect("MINTLEY PERMISSION", prefix=True)).split()
                assert old[3:] == ["trmnl", "5", "5"]
                await console.send("^foreground 0")
                await console.expect(f"MINTLEY DISMISS_PERMISSION {old[2]}")
                await console.send(f"~answer {old[2]} always")
                await console.send("^foreground 1")
                await console.send("^identity")
                await console.expect("MINTLEY TRMNL PAIRING ready - -")
                await console.send("^pair")
                await console.allow("trmnl", 5, "deny", scope=5)
                await console.expect("MINTLEY TRMNL PAIRING unavailable - -")
                await console.send("^identity")
                await console.expect("MINTLEY TRMNL PAIRING ready - -")
                await console.send("~inspect trmnl")
                denied = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                assert int(denied[5]) & 32 and denied[14] == "5"
                await console.send(f"~change {denied[2]} 5 ask")
                await console.expect("MINTLEY ACCESS", prefix=True)
                await console.send("^pair")
                await console.allow("trmnl", 5, "open", scope=5)
                identity = await console.expect("MINTLEY TRMNL PAIRING offline", prefix=True)
                virtual_mac = identity.split()[4]
                assert (int(virtual_mac.split(":")[0], 16) & 3) == 2
                await console.send("^foreground 0")
                await console.send("^identity")
                await console.expect("MINTLEY TRMNL PAIRING ready - -")
                await console.send("^foreground 1")
                await console.send("^source custom")
                await console.expect("MINTLEY TRMNL PREFERENCES custom 1800 1")
                await console.expect("MINTLEY TRMNL STATE offline")
                assert (display_requests, image_requests) == (5, 4)
            async with emulator(state, "trmnl-byos-restart", "--wifi") as console:
                await console.send("~hide-nav 1")
                await console.expect("MINTLEY HIDE-NAV 1")
                if not any("MINTLEY RADIO WIFI STATE connected" in line for line in console.recent):
                    await console.expect("MINTLEY RADIO WIFI STATE connected", prefix=True)
                await console.send("^foreground 1")
                await console.send("^o")
                await console.expect("MINTLEY TRMNL PREFERENCES custom 1800 1")
                await console.expect(f"MINTLEY TRMNL DATA {bitmap.hex()}")
                await console.expect("MINTLEY TRMNL STATE current")
                assert (display_requests, image_requests) == (6, 5)
                await console.send("^c")
                await console.send("^source local")
                await console.expect("MINTLEY TRMNL PREFERENCES local 1800 1")
                await console.send("^identity")
                await console.expect("MINTLEY TRMNL PAIRING ready - -")
                await console.send("^device-token mintley-local-test-fixture")
                await console.expect("MINTLEY TRMNL PAIRING linked - -")
        async with emulator(state, "trmnl-restart") as console:
            await console.expect("MINTLEY HIDE-NAV 1")
            await console.send("~hide-nav 0")
            await console.expect("MINTLEY HIDE-NAV 0")
            await console.send("^identity")
            await console.expect("MINTLEY TRMNL PAIRING linked - -")
            await console.send("^foreground 1")
            await console.send("^o")
            await console.expect("MINTLEY TRMNL PREFERENCES local 1800 1")
            await console.expect("MINTLEY TRMNL BACKGROUND 0")
            await console.expect("MINTLEY TRMNL IMAGE-ROTATION 270")
            await console.expect(f"MINTLEY TRMNL DATA {bitmap.hex()}")
            await console.expect("MINTLEY TRMNL STATE current")
            # Opening Cloud settings restores the link before the pairing page
            # opens. This boot deliberately has no internet connection.
            await console.send("^source cloud")
            await console.expect(f"MINTLEY TRMNL PAIRING linked {virtual_mac} -")
            await console.expect("MINTLEY TRMNL PREFERENCES cloud 1800 1")
            await console.send("^pair")
            await console.expect(f"MINTLEY TRMNL PAIRING linked {virtual_mac} -")
            await console.send("^special identify")
            await console.expect("MINTLEY TRMNL STATE action-failed")
    print("TRMNL local files, stable URL changes, scheduled holds, image reuse, background refresh after wake, and persisted display settings passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path, metavar="DIR", help="write app fixtures without booting")
    parser.add_argument("--ssh", action="store_true", help="check OpenSSH and SFTP over emulator networking")
    parser.add_argument("--trmnl", action="store_true", help="check local and custom TRMNL playlists")
    parser.add_argument("--sdk-example", type=Path, metavar="WASM", help="check the built Rust Notes example")
    options = parser.parse_args()
    if options.fixtures:
        options.fixtures.mkdir(parents=True, exist_ok=True)
        for name, package in FIXTURES.items():
            (options.fixtures / f"{name}.wasm").write_bytes(package)
    elif options.ssh:
        asyncio.run(smoke_ssh())
    elif options.trmnl:
        asyncio.run(smoke_trmnl())
    else:
        asyncio.run(smoke(options.sdk_example))
