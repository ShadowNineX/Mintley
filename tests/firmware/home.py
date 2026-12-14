"""Persist Home edits and the startup destination in disposable emulator flash."""
import asyncio
import importlib.util
from pathlib import Path
import tempfile

spec = importlib.util.spec_from_file_location("smoke_apps", Path(__file__).with_name("smoke-apps.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


DEFAULT = "1,0,300,0,0,420,0,0,480,0,0,540,0,0,0,0,0,0"
EDITED = "1,2,60,12000,0,450,1,0,480,0,0,540,0,0,0,0,0,0"


async def settings(console, layout, startup, alarms=DEFAULT, time_format=24, hostname="Mintley"):
    await console.expect(f"MINTLEY HOME {layout}")
    await console.expect(f"MINTLEY HOSTNAME {hostname}")
    await console.expect(f"MINTLEY TIME_FORMAT {time_format}")
    await console.expect(f"MINTLEY ALARMS {alarms}")
    await console.expect("MINTLEY SSH_STATE off")
    await console.expect(f"MINTLEY STARTUP {startup}")
    await console.catalog(request=False)


async def main():
    edited = "1,-t,-a,+c,-p,-s,+f"
    with tempfile.TemporaryDirectory(prefix="mintley-home-") as temp:
        state = Path(temp) / "flash.bin"
        async with smoke.emulator(state, "defaults") as console:
            await settings(console, "1,+c,-t,-a,-s,-p", "-")
            await console.send("~hostname Desk Display")
            await console.expect("MINTLEY HOSTNAME Desk Display")
            await console.send("~hostname bad.invalid")
            await console.expect("MINTLEY HOSTNAME_ERROR")
            await console.send("~time-format 12")
            await console.expect("MINTLEY TIME_FORMAT 12")
            await console.send("~time-format 24x")
            await console.expect("MINTLEY APP REJECTED transfer")
            await console.send(f"~alarms {EDITED}")
            await console.send(f"~home {edited}")
            await console.expect(f"MINTLEY HOME {edited}")
            await console.send("~startup trmnl")
            await console.expect("MINTLEY STARTUP trmnl")
        async with smoke.emulator(state, "reordered") as console:
            await settings(console, edited, "trmnl", EDITED, time_format=12, hostname="Desk Display")
            await console.send("~time-format 24")
            await console.expect("MINTLEY TIME_FORMAT 24")
            await console.send("~alarms 1,invalid")
            await console.expect("MINTLEY ALARMS_ERROR")
            for invalid in ("1,+c,+c", "1,-unknown", "2,-a"):
                await console.send(f"~home {invalid}")
                await console.expect(f"MINTLEY HOME {edited}")
            await console.send("~home 1")
            await console.expect("MINTLEY HOME 1")
            await console.send("~startup clock")
            await console.expect("MINTLEY STARTUP clock")
        async with smoke.emulator(state, "empty") as console:
            await settings(console, "1", "clock", EDITED, hostname="Desk Display")
            await console.send("~startup -")
            await console.expect("MINTLEY STARTUP -")
    print("Home, hostname, startup, alarms and time format survived restart; invalid settings were rejected and SSH stayed off.")


if __name__ == "__main__":
    asyncio.run(main())
