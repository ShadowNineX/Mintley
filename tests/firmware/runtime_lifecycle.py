"""Exercise retained-guest cancellation, faults and bounded resource recovery.

Uses only unsigned development fixtures and a disposable emulator state. No
network connection, credential or physical device is required.
"""

import argparse
import asyncio
import importlib.util
from pathlib import Path
import tempfile

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("smoke_apps", ROOT / "tests/firmware/smoke-apps.py")
apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(apps)


def name(value):
    value = value.encode("ascii")
    return apps.leb(len(value)) + value


def fault_after_request(fault):
    """A 1-page guest that requests app ID, then faults only on re-entry."""
    terminal = {
        "trap": b"\x00",  # unreachable
        "budget": b"\x03\x40\x0c\x00\x0b\x41\x00",  # infinite loop
        "memory": b"\x41\x80\x80\x04\x28\x02\x00\x1a\x41\x00",  # read byte 65536
    }[fault]
    # if global[0] then fault; else submit DeviceInformation("id") and yield.
    instructions = (b"\x23\x00\x04\x7f" + terminal + b"\x05"
                    + b"\x41\x05\x41\x00\x41\x02\x10\x00\x1a"
                    + b"\x41\x01\x24\x00\x41\x80\x80\x80\x80\x78\x0b")
    body = b"\x00" + instructions + b"\x0b"
    return (b"\0asm\x01\0\0\0"
            + apps.section(1, b"\x02\x60\x03\x7f\x7f\x7f\x01\x7f\x60\x00\x01\x7f")
            + apps.section(2, b"\x01" + name("mintley") + name("request") + b"\x00\x00")
            + apps.section(3, b"\x01\x01")
            + apps.section(5, b"\x01\x01\x01\x01")
            + apps.section(6, b"\x01\x7f\x01\x41\x00\x0b")
            + apps.section(7, b"\x01" + name("mintley_main") + b"\x00\x01")
            + apps.section(10, b"\x01" + apps.leb(len(body)) + body)
            + apps.section(11, b"\x01\x00\x41\x00\x0b\x02id"))


async def prompt(console, app):
    await console.send(f"~run {app}")
    await console.expect("MINTLEY APP RUNNING")
    line = await console.expect("MINTLEY PERMISSION", prefix=True)
    fields = line.split()
    assert len(fields) == 5 and fields[3:] == [app, "5"], line
    return int(fields[2])


async def cancel_cycle(console):
    old = await prompt(console, "event-a")
    await console.command("~close", "CLOSED")
    # A hidden prompt token must never authorize the retained instance.
    await console.send(f"~answer {old} always")
    fresh = await prompt(console, "event-a")
    assert old != fresh
    await console.send(f"~answer {fresh} back")
    await console.expect("MINTLEY APP RESULT 2")


async def smoke(examples, mode="all"):
    with tempfile.TemporaryDirectory(prefix="mintley-runtime-") as temp:
        async with apps.emulator(Path(temp) / "nvs.bin", "runtime-lifecycle") as console:
            await console.catalog(request=False)
            await console.install("probe", apps.FIXTURES["probe"])
            image = (examples / "events.wasm").read_bytes()
            for app in ("event-a", "event-b"):
                await console.install(app, apps.development_package(app, image, 1 << 5))
            for fault in ("trap", "budget", "memory"):
                app = "after-" + fault
                await console.install(app, apps.development_package(app, fault_after_request(fault), 1 << 5))

            # Uninstall a pending guest, then reject its stale answer after reinstall.
            stale = await prompt(console, "event-a")
            await console.command("~uninstall event-a", "REMOVED")
            await console.install("event-a", apps.development_package("event-a", image, 1 << 5))
            fresh = await prompt(console, "event-a")
            assert fresh != stale
            await console.send(f"~answer {stale} always")
            await console.send(f"~answer {fresh} back")
            await console.expect("MINTLEY APP RESULT 2")
            await cancel_cycle(console)

            # Warm the allocator and authorize each fault fixture once.
            for fault in ("trap", "budget", "memory"):
                token = await prompt(console, "after-" + fault)
                await console.send(f"~answer {token} always")
                await console.expect(f"MINTLEY APP FAULT {fault}")
                await console.run("probe", "RESULT 0")
            baseline = await console.heap()

            # Exercise new instances after resume faults and cancellation. The
            # same fixed pool must remain reusable; process heap is also sampled.
            for _ in range(12):
                if mode in ("all", "cancel"):
                    await cancel_cycle(console)
                for fault in ("trap", "budget", "memory"):
                    if mode in ("all", fault):
                        await console.run("after-" + fault, "FAULT " + fault)
                if mode in ("all", "probe"):
                    await console.run("probe", "RESULT 0")
            final = await console.heap()
            print(f"Heap {mode} baseline/final:", baseline, final, flush=True)
            assert final[1] >= baseline[1] - 4096, "internal heap did not recover"
            assert final[4] >= baseline[4] - 4096, "external heap did not recover"

            # Both slots are reusable after stress, and freeing either one
            # allows the probe to start while the other request is still retained.
            await prompt(console, "event-a")
            await prompt(console, "event-b")
            await console.run("probe", "FAULT capacity")
            first = await prompt(console, "event-a")
            await console.send(f"~answer {first} back")
            await console.expect("MINTLEY APP RESULT 2")
            await console.run("probe", "RESULT 0")
            second = await prompt(console, "event-b")
            await console.send(f"~answer {second} back")
            await console.expect("MINTLEY APP RESULT 2")
            await console.run("probe", "RESULT 0")
    print("Guest cancellation, resume faults, repeated runs and slot recovery passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--examples", type=Path,
                        default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    parser.add_argument("--mode", choices=("all", "cancel", "trap", "budget", "memory", "probe"),
                        default="all", help="repeat one lifecycle path to isolate heap changes")
    args = parser.parse_args()
    asyncio.run(smoke(args.examples, args.mode))
