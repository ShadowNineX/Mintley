"""Use a disposable ESP flash, SSH key, virtual AP and Bumble sensor."""
import asyncio
from pathlib import Path
import runpy
import socket
import tempfile

here = Path(__file__).parent
apps = runpy.run_path(str(here / "smoke-apps.py"))
settings = runpy.run_path(str(here / "smoke-settings.py"))
client = apps["client"]


async def test():
    with tempfile.TemporaryDirectory(prefix="mintley-terminal-") as temp:
        root = Path(temp)
        key = root / "identity"
        await client("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key))
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = str(sock.getsockname()[1])

        async def ssh(command, *, code=0, data=None):
            options = ["-tt"] if data is not None else []
            return await client(
                "ssh", "-F", "/dev/null", "-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes",
                "-o", "IdentityAgent=none", "-o", "StrictHostKeyChecking=accept-new",
                "-o", f"UserKnownHostsFile={root/'known_hosts'}", "-o", "GlobalKnownHostsFile=/dev/null",
                "-p", port, "-i", str(key), *options, "mintley@127.0.0.1", *command, code=code, data=data,
            )

        async with settings["virtual_peer"](0) as (hci, connected, disconnected):
            async with apps["emulator"](
                root / "nvs.bin", "console", "--ssh-port", port, "--ssh-key", f"{key}.pub",
                "--ble-hci", f"tcp:127.0.0.1:{hci}",
            ) as device:
                await device.expect("MINTLEY SSH READY 22")
                if not any("MINTLEY RADIO WIFI STATE connected" in line for line in device.recent):
                    await device.expect("MINTLEY RADIO WIFI STATE connected", prefix=True)
                result = await ssh([], data=b"wi\tsta\t\ncat /etc/os-r\t\nwifi s\t\t\x03\nexit\n")
                assert b"wifi status" in result and b"Wi-Fi on" in result
                assert b"ID=mintley" in result and b"scan  status" in result
                print("Command, subcommand and path completion passed.", flush=True)
                assert b"Stop SSH" in await ssh(["wifi off"], code=1)
                assert b"Stop SSH" in await ssh(["wifi disconnect"], code=1)
                assert settings["SSID"] in await ssh(["wifi scan"])
                assert settings["SSID"] in await ssh(["wifi list"])
                print("Wi-Fi scan, list and SSH link protection passed.", flush=True)
                assert settings["PEER_NAME"] in await ssh(["bluetooth scan"])
                assert b"connectable" in await ssh(["bluetooth list"])
                await ssh(["bluetooth connect 1"])
                await asyncio.wait_for(connected.wait(), 10)
                assert b"Connected" in await ssh(["bluetooth status"])
                await ssh(["bluetooth disconnect"])
                await asyncio.wait_for(disconnected.wait(), 10)
                assert b"off" in await ssh(["bluetooth off"])
                assert b"off" in await ssh(["bluetooth scan"], code=1)
                assert b"on" in await ssh(["bluetooth on"])
                print("Bluetooth scan, connect, disconnect and power passed.", flush=True)


if __name__ == "__main__":
    asyncio.run(test())
