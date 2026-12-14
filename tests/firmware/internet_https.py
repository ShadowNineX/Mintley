"""Opt-in Internet permission check using a synthetic DNS-over-HTTPS query."""

import argparse
import asyncio
import hashlib
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("smoke_apps", ROOT / "tests/firmware/smoke-apps.py")
apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(apps)


async def result(console, app, expected):
    line = await console.expect("MINTLEY APP RESULT", prefix=True, timeout=30)
    actual = int(line.split()[3])
    if actual != expected:
        raise RuntimeError(f"{app} returned {actual:#x}; expected {expected:#x}")


async def inspect(console, app, expected):
    await console.send(f"~inspect {app}")
    fields = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
    if fields[3] != app or tuple(map(int, fields[4:8])) != expected:
        raise RuntimeError(f"Unexpected grants for {app}")
    return fields[2]


async def exercise(console, app):
    await console.command(f"~run {app}", "RUNNING")
    await console.allow(app, 0, "always")
    await console.allow(app, 1, "always")
    # Bit zero requires a validated DNS reply. The two wrong-scope requests
    # are expected to return Denied, not to fail later at the transport.
    await result(console, app, 1)
    scope_token = await inspect(console, app, (3, 0, 0, 3))
    await console.send(f"~change {scope_token} 0 deny")
    await inspect(console, app, (3, 1, 0, 2))
    await console.command(f"~run {app}", "RUNNING")
    await result(console, app, 0)
    await inspect(console, app, (3, 1, 0, 2))


def sign(signer, example, app, directory, port, env):
    module = directory / f"{app}.wasm"
    package = directory / f"{app}.pkg"
    code = example.read_bytes()
    if code.count(b"PORT_") != 1:
        raise RuntimeError(f"Expected one private port placeholder in {example.name}")
    module.write_bytes(code.replace(b"PORT_", f"{port:05d}".encode("ascii")))
    subprocess.run(
        [str(signer), app, "1", "3", "0", str(module), str(package)],
        env=env,
        check=True,
    )
    return package.read_bytes()


def image_digests():
    image = apps.firmware_image()
    return tuple(hashlib.sha256(path.read_bytes()).digest()
                 for path in (image, image.with_suffix(".elf")))


async def smoke(signer, examples):
    private_connections = 0

    async def watch_private(_reader, writer):
        nonlocal private_connections
        private_connections += 1
        writer.close()
        await writer.wait_closed()

    original = image_digests()
    try:
        with tempfile.TemporaryDirectory(prefix="mintley-internet-") as temp:
            directory = Path(temp)
            async with await asyncio.start_server(watch_private, "127.0.0.1", 0) as listener:
                port = listener.sockets[0].getsockname()[1]
                env = {**os.environ, "MINTLEY_SIGNING_SEED": os.urandom(32).hex()}
                packages = {
                    f"https-{style}": sign(
                        signer, examples / f"internet_{style}.wasm", f"https-{style}",
                        directory, port, env,
                    )
                    for style in ("events", "async")
                }
                del env["MINTLEY_SIGNING_SEED"]
                async with apps.emulator(directory / "nvs.bin", "public-https", "--wifi") as console:
                    await console.catalog(request=False)
                    await console.expect("MINTLEY WIFI ONLINE", prefix=True, timeout=40)
                    for app, package in packages.items():
                        await console.install(app, package)
                        await exercise(console, app)
                if private_connections:
                    raise RuntimeError("An Internet request reached the private test listener")
    finally:
        if image_digests() != original:
            raise RuntimeError("The selected emulator artifacts changed during qualification")
    print("Event and async guests verified public HTTPS, scope denial and Internet revocation.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cloudflare", action="store_true", help=(
        "Allow a fixed A query for example.invalid over TLS to Cloudflare 1.1.1.1. "
        "The endpoint sees the connection's source IP and receives only the synthetic query."
    ))
    parser.add_argument("--signer", type=Path, default=ROOT / "target/debug/mintley-sign")
    parser.add_argument("--examples", type=Path,
                        default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    args = parser.parse_args()
    if not args.cloudflare:
        parser.error("--cloudflare is required to opt into the synthetic public HTTPS check")
    for name in ("MINTLEY_TRMNL_DEMO_PORT", "MINTLEY_TRMNL_DEVICE_TOKEN", "MINTLEY_TRMNL_ACCOUNT_TOKEN"):
        os.environ.pop(name, None)
    asyncio.run(smoke(args.signer, args.examples))
