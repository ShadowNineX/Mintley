"""Compare event and async SDK guests on a disposable ESP emulator.

Uses already-built examples and firmware; the timeout check takes at least two
minutes. No signer, physical device, credentials, or network service is used.
"""

import argparse
import asyncio
import importlib.util
from pathlib import Path
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("smoke_apps", ROOT / "tests/firmware/smoke-apps.py")
apps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(apps)


class Console(apps.Console):
    def __init__(self, process):
        super().__init__(process)
        self.pages = []
        self.results = []

    def observe(self, line):
        # Keep identifiers out of diagnostics even if the run fails.
        if line.startswith("MINTLEY PAGE "):
            self.pages.append(line)
        elif line.startswith("MINTLEY APP RESULT "):
            self.results.append(line)


async def inspect(console, app):
    await console.send(f"~inspect {app}")
    fields = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
    assert fields[3] == app
    return fields


async def set_choice(console, app, choice):
    fields = await inspect(console, app)
    scope = "" if choice == "ask" else " 1"
    await console.send(f"~change {fields[2]} 5 {choice}{scope}")
    updated = (await console.expect("MINTLEY ACCESS", prefix=True)).split()
    assert updated[3] == app
    assert list(map(int, updated[4:8])) == [32, 32 if choice == "deny" else 0, 0, 0]


async def prompt(console, app):
    await console.send(f"~run {app}")
    await console.expect("MINTLEY APP RUNNING")
    fields = (await console.expect("MINTLEY PERMISSION", prefix=True)).split()
    assert len(fields) == 5 and fields[3:] == [app, "5"]
    return int(fields[2])


async def outcome(console, app, result, page_count, start_pages, start_results):
    await console.expect(f"MINTLEY APP RESULT {result}")
    await inspect(console, app)
    assert len(console.pages) - start_pages == page_count, "wrong number of page effects"
    assert len(console.results) - start_results == 1, "duplicate or missing result"
    if page_count:
        fields = console.pages[-1].split()
        assert len(fields) == 4 and fields[2] == b"Device".hex()
        body = bytes.fromhex(fields[3])
        assert len(body) == 64 and all(c in b"0123456789abcdef" for c in body)


async def run_style(style, image, directory):
    app = "sdk-" + style
    error = 2 if style == "events" else 1
    async with apps.emulator(directory / "nvs.bin", style, timeout="300s",
                             console_type=Console) as console:
        await console.catalog(request=False)
        await console.install(app, apps.development_package(app, image, 1 << 5))
        await console.install("trap", apps.FIXTURES["trap"])

        # A trap in the other slot must neither consume this request nor
        # revive the hidden prompt. Only the new token may publish a page.
        old = await prompt(console, app)
        await console.run("trap", "FAULT trap")
        fresh = await prompt(console, app)
        assert old != fresh
        await console.send(f"~answer {old} always")
        state = await inspect(console, app)
        assert list(map(int, state[4:8])) == [32, 0, 0, 0]
        assert not console.pages and not console.results
        await console.send(f"~answer {fresh} open")
        await outcome(console, app, 0, 1, 0, 0)

        for choice in ("deny", "back"):
            await set_choice(console, app, "ask")
            pages, results = len(console.pages), len(console.results)
            token = await prompt(console, app)
            await console.send(f"~answer {token} {choice}")
            await outcome(console, app, error, 0, pages, results)

        # An answer to a hidden token cannot grant access, even if a fresh
        # prompt exists; only the fresh answer can finish the request.
        await set_choice(console, app, "ask")
        pages, results = len(console.pages), len(console.results)
        old = await prompt(console, app)
        await console.send("~visible -")
        await console.expect(f"MINTLEY DISMISS_PERMISSION {old}")
        await console.send(f"~visible {app}")
        fields = (await console.expect("MINTLEY PERMISSION", prefix=True)).split()
        fresh = int(fields[2])
        assert fields[3:] == [app, "5"] and fresh != old
        await console.send(f"~answer {old} always")
        state = await inspect(console, app)
        assert list(map(int, state[4:8])) == [32, 0, 0, 0]
        assert (len(console.pages), len(console.results)) == (pages, results)
        await console.send(f"~answer {fresh} back")
        await outcome(console, app, error, 0, pages, results)

        # Revocation while hidden wins over the obsolete approval token.
        await set_choice(console, app, "ask")
        pages, results = len(console.pages), len(console.results)
        old = await prompt(console, app)
        await console.send("~visible -")
        await console.expect(f"MINTLEY DISMISS_PERMISSION {old}")
        await set_choice(console, app, "deny")
        await console.send(f"~answer {old} always")
        state = await inspect(console, app)
        assert list(map(int, state[4:8])) == [32, 32, 0, 0]
        assert (len(console.pages), len(console.results)) == (pages, results)
        # Changing a grant invalidates the retained guest. A new launch sees
        # the denial; the old response cannot recreate or authorize it.
        await console.send(f"~run {app}")
        await console.expect("MINTLEY APP RUNNING")
        await outcome(console, app, error, 0, pages, results)

        # Keep the actual guest request pending for its real 120-second limit.
        await set_choice(console, app, "ask")
        pages, results = len(console.pages), len(console.results)
        started = time.monotonic()
        old = await prompt(console, app)
        await console.expect(f"MINTLEY DISMISS_PERMISSION {old}", timeout=150)
        await outcome(console, app, error, 0, pages, results)
        assert time.monotonic() - started >= 115, "pending request timed out too early"
        await console.send(f"~answer {old} always")
        state = await inspect(console, app)
        assert list(map(int, state[4:8])) == [32, 0, 0, 0]
        assert (len(console.pages), len(console.results)) == (pages, results + 1)
    print(f"{style}: trap isolation, grant, deny, Back, stale/revoked replies and 120s timeout passed", flush=True)


async def main(examples):
    with tempfile.TemporaryDirectory(prefix="mintley-sdk-equivalence-") as temp:
        root = Path(temp)
        for name in ("events", "async"):
            (root / name).mkdir()
        await asyncio.gather(
            run_style("events", (examples / "events.wasm").read_bytes(), root / "events"),
            run_style("async", (examples / "async_app.wasm").read_bytes(), root / "async"),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--examples", type=Path,
                        default=ROOT / "target/wasm32-unknown-unknown/release/examples")
    args = parser.parse_args()
    asyncio.run(main(args.examples))
