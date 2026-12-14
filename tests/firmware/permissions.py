"""Exercise SDK permission prompts and retained guest state on the ESP emulator.

Build the SDK Wasm examples and mintley-sign first; see docs/sdk.md.
"""

import argparse
import asyncio
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("smoke_apps", ROOT / "tests/firmware/smoke-apps.py")
smoke_apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke_apps)


def sign(signer, example, app_id, permission, output, env, *, version=1, extra=0, services=0):
    subprocess.run(
        [str(signer), app_id, str(version), str(1 << permission | extra), str(services),
         str(example), str(output)],
        env=env, check=True,
    )
    return output.read_bytes()


async def prompt(console, app_id, permission):
    await console.send(f"~run {app_id}")
    await console.expect("MINTLEY APP RUNNING")
    line = await console.expect("MINTLEY PERMISSION", prefix=True)
    parts = line.split()
    assert len(parts) == 5 and parts[3:] == [app_id, str(permission)], line
    return int(parts[2])


async def inspect(console, app_id):
    await console.send(f"~inspect {app_id}")
    fields = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
    assert fields[3] == app_id
    return int(fields[2]), list(map(int, fields[4:9]))


async def result_without_toast(console, result):
    async with asyncio.timeout(15):
        while line := await console.process.stdout.readline():
            text = line.decode(errors="replace").strip()
            console.recent.append(text)
            if text.startswith("MINTLEY TOAST "):
                raise AssertionError(f"unexpected toast: {text}")
            if text == f"MINTLEY APP RESULT {result}":
                return
    raise RuntimeError("emulator exited before app result")


async def smoke(signer, examples):
    with tempfile.TemporaryDirectory(prefix="mintley-permissions-") as temp:
        temp = Path(temp)
        # A fresh throwaway test key exists only in this child's environment.
        env = os.environ.copy()
        env["MINTLEY_SIGNING_SEED"] = os.urandom(32).hex()
        packages = {}
        for app_id, example, permission in [
            ("events", "events", 5), ("async", "async_app", 5),
            ("notify-deny", "notification", 2), ("notify-ok", "notification", 2),
        ]:
            packages[app_id] = sign(signer, examples / f"{example}.wasm", app_id,
                                    permission, temp / f"{app_id}.pkg", env)
        image = examples / "events.wasm"
        upgrade = sign(signer, image, "events", 5, temp / "update.pkg", env,
                       version=2, extra=1 << 2)
        job = sign(signer, examples / "service.wasm", "job", 6, temp / "service.pkg",
                   env, extra=1 << 2, services=1)
        ongoing = sign(signer, examples / "ongoing.wasm", "ongoing", 6, temp / "ongoing.pkg",
                       env, extra=(1 << 2) | (1 << 7), services=3)
        env["MINTLEY_SIGNING_SEED"] = os.urandom(32).hex()
        other = sign(signer, image, "events", 5, temp / "other.pkg", env, version=2)
        del env["MINTLEY_SIGNING_SEED"]
        async with smoke_apps.emulator(temp / "nvs.bin", "permissions") as console:
            await console.catalog(request=False)
            await console.install("probe", smoke_apps.FIXTURES["probe"])
            for app_id, package in packages.items():
                await console.install(app_id, package)
            await console.heap("installed")

            first = await prompt(console, "events", 5)
            # Covering a retained app cancels its prompt. Another app cannot
            # make the hidden turn visible or use the old prompt token.
            await console.send("~visible -")
            await console.expect(f"MINTLEY DISMISS_PERMISSION {first}")
            await console.send("~visible async")
            await console.send(f"~answer {first} always")
            _, policy = await inspect(console, "events")
            assert policy == [32, 0, 0, 0, 0], policy
            await console.send("~visible events")
            fresh = (await console.expect("MINTLEY PERMISSION", prefix=True)).split()
            assert fresh[3:] == ["events", "5"] and int(fresh[2]) != first
            await console.run("probe", "RESULT 0")
            await console.heap("clock")
            async_first = await prompt(console, "async", 5)
            await console.heap("two-pending")
            await console.run("probe", "FAULT capacity")
            second = await prompt(console, "events", 5)
            assert second != first, "reopened prompt reused its token"
            await console.send(f"~answer {first} always")
            await console.send(f"~answer {second} open")
            await console.expect("MINTLEY APP RESULT 0")
            _, policy = await inspect(console, "events")
            assert policy == [32, 0, 32, 0, 0], policy

            token = await prompt(console, "async", 5)
            assert token != async_first, "reopened prompt reused its token"
            await console.send(f"~answer {token} back")
            await result_without_toast(console, 1)
            token = await prompt(console, "async", 5)
            await console.send(f"~answer {token} deny")
            await result_without_toast(console, 1)

            token = await prompt(console, "notify-deny", 2)
            await console.send(f"~answer {token} deny")
            await result_without_toast(console, 1)

            token = await prompt(console, "notify-ok", 2)
            await console.send(f"~answer {token} open")
            await console.expect(f"MINTLEY TOAST {b'SDK test notification'.hex()}")
            await console.expect("MINTLEY APP RESULT 0")
            await console.heap("completed")

            damaged = bytearray(upgrade)
            damaged[-1] ^= 1
            for rejected in (damaged, other, image.read_bytes(), packages["events"]):
                await console.install("events", rejected, "REJECTED invalid")
            await console.run("events", "RESULT 0")
            await console.install("events", upgrade)
            _, policy = await inspect(console, "events")
            assert policy == [36, 0, 32, 0, 0], policy

        async with smoke_apps.emulator(temp / "nvs.bin", "reopen") as console:
            await console.catalog("probe", *packages, request=False)
            await console.run("async", "RESULT 1")
            await console.run("events", "RESULT 0")
            token, policy = await inspect(console, "events")
            assert policy == [36, 0, 32, 0, 0], policy
            # Neither a folder nor TRMNL's private scope is a guest reading.
            for scope in (3, 5):
                await console.send(f"~change {token} 5 always {scope}")
                checked = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
                assert checked[6:8] == ["32", "0"] and checked[14] == "1"
                token = checked[2]
            # Replacing the identifier with Battery withdraws identifier access.
            await console.send(f"~change {checked[2]} 5 always 2")
            changed = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
            assert changed[6:8] == ["0", "32"] and changed[14] == "2"
            await console.send(f"~change {checked[2]} 5 always 1")
            request = await prompt(console, "events", 5)
            await console.send(f"~answer {request} back")
            await result_without_toast(console, 2)
            token, policy = await inspect(console, "events")
            assert policy == [36, 0, 0, 32, 0], policy
            await console.send(f"~change {token} 5 ask")
            await console.expect("MINTLEY ACCESS", prefix=True)
            stale = await prompt(console, "events", 5)
            await console.command("~uninstall events", "REMOVED")
            await console.install("events", upgrade)
            fresh = await prompt(console, "events", 5)
            await console.send(f"~answer {stale} always")
            await console.send(f"~answer {fresh} deny")
            await console.expect("MINTLEY APP RESULT 2")
            _, policy = await inspect(console, "events")
            assert policy == [36, 32, 0, 0, 0], policy

            await console.install("job", job)
            token = await prompt(console, "job", 2)
            await console.send(f"~answer {token} always")
            await console.expect(f"MINTLEY TOAST {b'Service setup'.hex()}")
            await console.allow("job", 6)
            await console.expect("MINTLEY APP RESULT 0")
            await console.run("probe", "RESULT 0")
            await console.expect(f"MINTLEY TOAST {b'Service ran'.hex()}", timeout=30)
            await console.heap("service")

            # The service starts with a separate, bounded wake hold. Its other
            # job has no notification grant and must not interrupt the probe.
            await console.install("ongoing", ongoing)
            await console.send("~run ongoing")
            await console.expect("MINTLEY APP RUNNING")
            await console.allow("ongoing", 6)
            await console.allow("ongoing", 7)
            await console.expect("MINTLEY APP RESULT 0")
            await console.run("probe", "RESULT 0")
            await console.send("~sleep-held")
            await console.expect("MINTLEY SLEEP_HELD 1")
            await asyncio.sleep(6)
            _, policy = await inspect(console, "ongoing")
            assert policy == [196, 0, 0, 192, 1], policy
            assert not any(line.startswith("MINTLEY PERMISSION ") and line.endswith(" ongoing 2")
                           for line in console.recent)
            assert f"MINTLEY TOAST {b'Job finished'.hex()}" not in console.recent
            await console.run("ongoing", "RESULT 0")
            await console.allow("ongoing", 2)
            await console.expect(f"MINTLEY TOAST {b'Job finished'.hex()}")
            token, policy = await inspect(console, "ongoing")
            assert policy == [196, 0, 0, 196, 1], policy
            await console.send(f"~stop-service {token}")
            await console.expect("MINTLEY ACCESS", prefix=True)
            _, policy = await inspect(console, "ongoing")
            assert policy[-1] == 0
            await console.send("~sleep-held")
            await console.expect("MINTLEY SLEEP_HELD 0")
            token, _ = await inspect(console, "ongoing")
            await console.send(f"~change {token} 7 open")
            await console.expect("MINTLEY ACCESS", prefix=True)
            await console.run("ongoing", "RESULT 0")
            await console.send("~sleep-held")
            await console.expect("MINTLEY SLEEP_HELD 1")
            for owner in ["-", "ongoing"]:
                await console.send(f"~visible {owner}")
                await console.send("~sleep-held")
                await console.expect("MINTLEY SLEEP_HELD 0")
            print("Ongoing service, separate hold, deferred consent and stop passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--signer", type=Path, default=ROOT / "target/debug/mintley-sign")
    parser.add_argument("--examples", type=Path,
                        default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    args = parser.parse_args()
    asyncio.run(smoke(args.signer, args.examples))
