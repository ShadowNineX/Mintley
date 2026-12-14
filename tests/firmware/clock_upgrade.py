"""Boot a pre-native Clock emulator image and upgrade its disposable flash."""

import argparse
import asyncio
import importlib.util
import os
from pathlib import Path
import shutil
import tempfile
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("smoke_apps", Path(__file__).with_name("smoke-apps.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


async def upgrade(previous):
    with tempfile.TemporaryDirectory(prefix="mintley-clock-upgrade-") as temp:
        root = Path(temp)
        state = root / "flash.bin"
        old = root / "target" / "esp32s3"
        old.mkdir(parents=True)
        for file in ("mintley.bin", "mintley.elf"):
            shutil.copyfile(previous / file, old / file)
        legacy = {"MINTLEY_FIRMWARE_OUTPUT": str(old.parent)}
        with patch.dict(os.environ, legacy):
            async with smoke.emulator(state, "legacy") as console:
                await console.catalog("clock", request=False)
                await console.install("demo", smoke.FIXTURES["healthy"])
                await console.send("~startup clock")
                await console.expect("MINTLEY STARTUP clock")
                await console.send("~home 1,-@clock,+t,-a,+c")
                await console.expect("MINTLEY HOME 1,-@clock,+t,-a,+c")
                await console.send("1")
                await console.expect("MINTLEY FRAME RUNNING 25")
                await console.send("2")
                await console.expect("MINTLEY FRAME PAUSED 25")

        async with smoke.emulator(state, "upgrade") as console:
            await console.expect("MINTLEY HOME 1,+t,-a,+c")
            await console.expect("MINTLEY STARTUP clock")
            await console.catalog("demo", request=False)
            await console.expect("MINTLEY FRAME PAUSED 25")
            await console.command("~uninstall clock", "REJECTED protected")
            await console.run("demo", "RESULT 42")

        # A rollback in this isolated test must still find the original guest.
        with patch.dict(os.environ, legacy):
            async with smoke.emulator(state, "rollback") as console:
                await console.catalog("clock", "demo", request=False)
                await console.expect("MINTLEY FRAME PAUSED 25")
                await console.run("clock", "RESULT 0")
    print("Native Clock kept the startup choice, Home layout, Focus state, unrelated guest and rollback data.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, help="Pre-native Clock emulator artifact directory")
    asyncio.run(upgrade(parser.parse_args().previous))
