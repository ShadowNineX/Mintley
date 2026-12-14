"""Exercise bounded app BLE reads against a synthetic Bumble sensor on the ESP emulator."""

import argparse
import asyncio
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]

def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module

apps = load("smoke_apps", "tests/firmware/smoke-apps.py")
settings = load("smoke_settings", "tests/firmware/smoke-settings.py")


def package(signer, wasm, app, directory, env, permissions=16, services=0):
    output = directory / f"{app}.pkg"
    subprocess.run([str(signer), app, "1", str(permissions), str(services), str(wasm), str(output)],
                   env=env, check=True)
    return output.read_bytes()


async def prompt(console, app, address):
    await console.send(f"~run {app}")
    await console.expect("MINTLEY APP RUNNING")
    line = await console.expect("MINTLEY PERMISSION", prefix=True)
    fields = line.split()
    scope = int.from_bytes(b"\x01\x00" + address, "big")
    assert len(fields) == 6 and fields[3:] == [app, "4", str(scope)], line
    return int(fields[2])


async def smoke(signer, examples):
    with tempfile.TemporaryDirectory(prefix="mintley-sensor-") as temp:
        temp = Path(temp)
        env = os.environ.copy()
        env["MINTLEY_SIGNING_SEED"] = os.urandom(32).hex()
        fixtures = {
            name: package(signer, examples / f"{wasm}.wasm", name, temp, env)
            for name, wasm in [("sensor-deny", "sensor"), ("sensor-ok", "sensor"),
                               ("sensor-wrong", "sensor_wrong_peer")]
        }
        fixtures["sensor-log"] = package(signer, examples / "sensor_logger.wasm", "sensor-log",
                                         temp, env, permissions=(1 << 3) | (1 << 4) | (1 << 6),
                                         services=1)
        assert fixtures["sensor-log"][:8] == b"MINTPKG1"
        assert int.from_bytes(fixtures["sensor-log"][36:38], "little") == (1 << 3) | (1 << 4) | (1 << 6)
        assert int.from_bytes(fixtures["sensor-log"][38:40], "little") == 1
        del env["MINTLEY_SIGNING_SEED"]
        async with settings.virtual_peer(0) as (port, connected, disconnected):
            async with apps.emulator(temp / "nvs.bin", "sensor", "--ble-hci", f"tcp:127.0.0.1:{port}") as console:
                await console.catalog(request=False)
                await console.install("probe", apps.FIXTURES["probe"])
                for name, data in fixtures.items():
                    await console.install(name, data)
                await console.send("!bs")
                await console.expect("MINTLEY RADIO BLE STATE scanning")
                line = await console.expect("MINTLEY RADIO BLE ITEM", prefix=True)
                fields = line.split()
                assert fields[7] == settings.PEER_NAME.hex(), line
                await console.expect("MINTLEY RADIO BLE STATE ready")
                await console.send(f"!bc:{fields[4]}")
                await console.expect("MINTLEY RADIO BLE STATE connected")
                await asyncio.wait_for(connected.wait(), 5)

                peer = bytes.fromhex("d2bbccddeeff")
                token = await prompt(console, "sensor-deny", peer)
                await console.send(f"~answer {token} deny")
                await console.expect("MINTLEY APP RESULT 1")

                token = await prompt(console, "sensor-wrong", bytes.fromhex("d2bbccddee fe"))
                await console.send(f"~answer {token} always")
                await console.expect("MINTLEY APP RESULT 1")

                token = await prompt(console, "sensor-ok", peer)
                await console.send(f"~answer {token} always")
                await console.expect("MINTLEY APP RESULT 0")

                # Grant exactly Documents and the selected sensor, then allow
                # the declared background service to run after the probe opens.
                await console.send("~run sensor-log")
                await console.expect("MINTLEY APP RUNNING")
                await console.allow("sensor-log", 3, "always")
                line = await console.expect("MINTLEY PERMISSION", prefix=True)
                fields = line.split()
                scope = int.from_bytes(b"\x01\x00" + peer, "big")
                assert len(fields) == 6 and fields[3:] == ["sensor-log", "4", str(scope)], line
                await console.send(f"~answer {fields[2]} always")
                await console.allow("sensor-log", 6, "always")
                await console.expect(f"MINTLEY PAGE {b'Sensor log'.hex()} {b'Waiting for sample'.hex()}")
                await console.expect("MINTLEY APP RESULT 0")
                await console.run("probe", "RESULT 0")
                await asyncio.sleep(15)
                await console.send("~run sensor-log")
                await console.expect("MINTLEY APP RUNNING")
                await console.expect(f"MINTLEY PAGE {b'Sensor log'.hex()} {settings.PEER_NAME.hex()}")
                await console.expect("MINTLEY APP RESULT 0")
                # The OS can stop a scheduled logger between samples.
                await console.send("~inspect sensor-log")
                status = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                assert status[3:9] == ["sensor-log", "88", "0", "0", "88", "1"]
                await console.send(f"~stop-service {status[2]}")
                stopped = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                assert stopped[3:9] == ["sensor-log", "88", "0", "0", "88", "0"]

                await console.send("~inspect sensor-ok")
                active = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                await console.send(f"~change {active[2]} 4 deny")
                await console.expect("MINTLEY ACCESS", prefix=True)
                # Standby must tear down a live link. Waking and denied reads
                # must not reconnect, even for an app that used this peer.
                connected.clear()
                await console.send("s")
                await console.expect("MINTLEY POWER ASLEEP")
                await asyncio.wait_for(disconnected.wait(), 10)
                disconnected.clear()
                await console.send("s")
                await console.expect("MINTLEY POWER AWAKE")
                await console.run("sensor-ok", "RESULT 1")
                await console.run("sensor-wrong", "RESULT 1")
                assert not connected.is_set()
                await console.send("~inspect sensor-ok")
                denied = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                assert denied[3:8] == ["sensor-ok", "16", "16", "0", "0"]
                await console.send(f"~change {denied[2]} 4 always")
                await console.expect("MINTLEY ACCESS", prefix=True)
                await console.run("sensor-ok", "RESULT 0")
                assert connected.is_set()
                await console.send("!bd")
                await console.expect("MINTLEY RADIO BLE STATE idle")
                await asyncio.wait_for(disconnected.wait(), 5)
                await console.run("sensor-ok", "RESULT 1")

        # A reboot loses in-memory registrations but preserves Documents and
        # grants. A fresh synthetic peer with the same address supplies a
        # different value, proving the reopened schedule actually ran again.
        original_name = settings.PEER_NAME
        settings.PEER_NAME = b"New sensor reading"
        try:
            async with settings.virtual_peer(0) as (port, connected, disconnected):
                async with apps.emulator(temp / "nvs.bin", "sensor-restart", "--ble-hci", f"tcp:127.0.0.1:{port}") as console:
                    await console.catalog("probe", *fixtures, request=False)
                    await console.send("~inspect sensor-log")
                    status = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                    assert status[3:9] == ["sensor-log", "88", "0", "0", "88", "0"]
                    await console.send("!bs")
                    await console.expect("MINTLEY RADIO BLE STATE scanning")
                    fields = (await console.expect("MINTLEY RADIO BLE ITEM", prefix=True)).split()
                    assert fields[7] == settings.PEER_NAME.hex(), fields
                    await console.expect("MINTLEY RADIO BLE STATE ready")
                    await console.send(f"!bc:{fields[4]}")
                    await console.expect("MINTLEY RADIO BLE STATE connected")
                    await asyncio.wait_for(connected.wait(), 5)

                    for attempt in range(2):
                        await console.send("~run sensor-log")
                        await console.expect("MINTLEY APP RUNNING")
                        page = (await console.expect("MINTLEY PAGE", prefix=True)).split()
                        assert page[2] == b"Sensor log".hex()
                        allowed = {original_name.hex()} if attempt == 0 else {original_name.hex(), settings.PEER_NAME.hex()}
                        assert page[3] in allowed, page
                        await console.expect("MINTLEY APP RESULT 0")
                        await console.send("~inspect sensor-log")
                        status = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                        assert status[3:9] == ["sensor-log", "88", "0", "0", "88", "1"]
                    await console.run("probe", "RESULT 0")
                    await asyncio.sleep(15)
                    await console.send("~run sensor-log")
                    await console.expect("MINTLEY APP RUNNING")
                    await console.expect(f"MINTLEY PAGE {b'Sensor log'.hex()} {settings.PEER_NAME.hex()}")
                    await console.expect("MINTLEY APP RESULT 0")
        finally:
            settings.PEER_NAME = original_name
    print("BLE permissions, background Documents log, restart and disconnect passed.")


async def clock_peer():
    """Give the Rust simulator test an ESP console connected to a synthetic peer."""
    with tempfile.TemporaryDirectory(prefix="mintley-clock-sensor-") as temp:
        async with settings.virtual_peer(0) as (port, _, _):
            # Inherit the simulator's pipes so its normal transport handles
            # installation, reports, visibility changes and guest requests.
            process = await asyncio.create_subprocess_exec(
                "bash", str(apps.RUNNER), "--timeout", "90s",
                "--ble-hci", f"tcp:127.0.0.1:{port}",
                env={**os.environ, "MINTLEY_ESP_STATE": str(Path(temp) / "clock.bin")},
            )
            if await process.wait() != 0:
                raise RuntimeError("Sensor and Clock emulator exited abnormally")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clock-peer", action="store_true",
                        help="run a disposable ESP with the simulator's stdin and stdout")
    parser.add_argument("--signer", type=Path, default=ROOT / "target/debug/mintley-sign")
    parser.add_argument("--examples", type=Path,
                        default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    args = parser.parse_args()
    asyncio.run(clock_peer() if args.clock_peer else smoke(args.signer, args.examples))
