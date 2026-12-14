"""Opt-in physical X test. Installs two disposable apps and removes only those IDs."""
import argparse
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "firmware/tools"))
from usb_install import Rejected, terminal


def fixture(args, directory, seed, app_id, example, version):
    output = directory / f"{app_id}-{version}.pkg"
    subprocess.run(
        [str(args.signer), app_id, str(version), "32", "0",
         str(args.examples / f"{example}.wasm"), str(output)],
        env={**os.environ, "MINTLEY_SIGNING_SEED": seed}, check=True,
        stdout=subprocess.DEVNULL,
    )
    return output.read_bytes()


def expect_rejection(client, app_id, package):
    try:
        client.install(app_id, package)
    except Rejected:
        return
    raise AssertionError("The installer accepted an invalid replacement")


def run(args, directory):
    suffix = secrets.token_hex(4)
    events = f"evt-{suffix}"
    asynchronous = f"async-{suffix}"
    seed = secrets.token_hex(32)
    packages = {
        events: fixture(args, directory, seed, events, "events", 1),
        asynchronous: fixture(args, directory, seed, asynchronous, "async_app", 1),
    }
    update = fixture(args, directory, seed, events, "events", 2)
    other = fixture(args, directory, secrets.token_hex(32), events, "events", 3)
    del seed
    owned = set()
    with terminal(args.port) as client:
        original = client.catalog()
        if any(name.encode() in original for name in packages):
            raise RuntimeError("Test name collision")
    print(f"Temporary IDs {events} and {asynchronous}", flush=True)
    try:
        with terminal(args.port) as client:
            for name, package in packages.items():
                owned.add(name)
                client.install(name, package)
            if not all(name.encode() in client.catalog() for name in packages):
                raise RuntimeError("Missing installed fixture")
            print("Both signed fixtures installed.", flush=True)
        if args.interactive:
            input("Open each app, test consent and return Home. Press Enter to update. ")
        with terminal(args.port) as client:
            expect_rejection(client, events, update[:-1] + bytes([update[-1] ^ 1]))
            expect_rejection(client, events, other)
            client.install(events, update)
            expect_rejection(client, events, packages[events])
            print("Tampering, publisher change and downgrade rejected. Signed update passed.", flush=True)
        if args.interactive:
            input("Reopen the event app, check its decision and return Home. Press Enter to clean up. ")
    finally:
        if owned:
            with terminal(args.port) as client:
                for name in sorted(owned):
                    if name.encode() in client.catalog():
                        if b"Removed " + name.encode() not in client.command(f"apps remove {name}"):
                            raise RuntimeError(f"Could not remove temporary fixture {name}")
                if client.catalog() != original:
                    raise RuntimeError("App catalog differs after fixture cleanup")
                print("Verified original app catalog after cleanup.", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    parser.add_argument("--signer", type=Path, required=True)
    parser.add_argument("--examples", type=Path, required=True)
    parser.add_argument("--interactive", action="store_true", help="Pause for touchbar checks")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="mintley-usb-test-") as temp:
        run(args, Path(temp))
