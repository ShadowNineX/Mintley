"""Run all eight SDK operations together on isolated ESP flash and local test devices."""

import argparse
import asyncio
import os
from pathlib import Path
import tempfile

from sensor import ROOT, apps, package, settings

SENSOR = int.from_bytes(b"\x01\x00" + bytes.fromhex("d2bbccddeeff"), "big")
TOAST = f"MINTLEY TOAST {b'Fixture ready'.hex()}"


async def run(console, name, choice):
    await console.command(f"~run {name}", "RUNNING")
    for operation in range(8):
        await console.allow(name, operation, choice, scope=SENSOR if operation == 4 else None)
    # Internet can never fetch the local-only URL, even with an Always grant.
    result = await console.expect("MINTLEY APP RESULT", prefix=True)
    mask = int(result.split()[3])
    assert mask == (254 if choice == "always" else 0), f"{name} operation mask {mask:#x}"
    await console.send(f"~inspect {name}")
    status = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
    assert status[3] == name and status[4] == "255"
    assert status[12:15] == ["3", str(SENSOR), "1"]
    return status


async def smoke(signer, examples):
    requests = []

    async def serve(reader, writer):
        try:
            head = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), 5)
            requests.append(head.split(b"\r\n", 1)[0].split(b" ")[:2])
            writer.write(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsample")
            await writer.drain()
        finally:
            writer.close()
            await writer.wait_closed()

    with tempfile.TemporaryDirectory(prefix="mintley-matrix-") as temp:
        temp = Path(temp)
        async with await asyncio.start_server(serve, "127.0.0.1", 0) as server:
            # Patch only the port placeholder in a temporary copy before signing.
            port = server.sockets[0].getsockname()[1]
            data = (examples / "permission_matrix.wasm").read_bytes()
            assert data.count(b"PORT_") == 1
            module = temp / "matrix.wasm"
            module.write_bytes(data.replace(b"PORT_", f"{port:05d}".encode()))
            env = {**os.environ, "MINTLEY_SIGNING_SEED": os.urandom(32).hex()}
            packages = {name: package(signer, module, name, temp, env, permissions=255, services=1)
                        for name in ("grant-all", "deny-all")}
            del env["MINTLEY_SIGNING_SEED"]

            async with settings.virtual_peer(0) as (hci, connected, _):
                async with apps.emulator(temp / "flash", "permission-matrix", "--wifi",
                                         "--ble-hci", f"tcp:127.0.0.1:{hci}") as console:
                    await console.catalog(request=False)
                    for name, signed in packages.items():
                        await console.install(name, signed)
                    await console.send("!bs")
                    await console.expect("MINTLEY RADIO BLE STATE scanning")
                    fields = (await console.expect("MINTLEY RADIO BLE ITEM", prefix=True)).split()
                    assert fields[7] == settings.PEER_NAME.hex()
                    await console.expect("MINTLEY RADIO BLE STATE ready")
                    await console.send(f"!bc:{fields[4]}")
                    await console.expect("MINTLEY RADIO BLE STATE connected")
                    await asyncio.wait_for(connected.wait(), 5)
                    allowed = await run(console, "grant-all", "always")
                    assert allowed[5:9] == ["0", "0", "255", "1"]
                    assert list(console.recent).count(TOAST) == 1
                    assert requests == [[b"GET", b"/sample"]]
                    await console.send("~sleep-held")
                    await console.expect("MINTLEY SLEEP_HELD 1")

                    # Identical code and signer with a different app ID must
                    # ask again. No additional HTTP request or toast may occur.
                    console.recent.clear()
                    denied = await run(console, "deny-all", "deny")
                    assert denied[5:9] == ["255", "0", "0", "0"]
                    assert TOAST not in console.recent
                    assert requests == [[b"GET", b"/sample"]]
                    await console.send("~sleep-held")
                    await console.expect("MINTLEY SLEEP_HELD 1")

                    await console.send("~inspect grant-all")
                    current = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                    await console.send(f"~change {current[2]} 7 deny")
                    revoked = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                    assert revoked[5:9] == ["128", "0", "127", "0"]
                    await console.send("~sleep-held")
                    await console.expect("MINTLEY SLEEP_HELD 0")
    print("Both signed identities exercised all eight permissions, network separation and hold revocation.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--signer", type=Path, default=ROOT / "target/debug/mintley-sign")
    parser.add_argument("--examples", type=Path, default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    args = parser.parse_args()
    asyncio.run(smoke(args.signer, args.examples))
