"""Install Mintley or restore a verified X backup. Dry run unless --apply is given."""
import argparse
from hashlib import md5, sha256
from pathlib import Path
import struct

import esptool

from stock_backup import SIZE, TABLE, connect, device_id, load, require

ROOT = Path(__file__).resolve().parents[2]
SECTOR = 0x1000
NVS = 0x9000
APP = 0x10000
FILES = 0x610000
FILES_SIZE = 0x900000
S3 = b"\x09\x00"


def digest(data):
    return md5(data).hexdigest()


def same(esp, offset, data):
    return esp.flash_md5sum(offset, len(data)) == digest(data)


def artifacts():
    directory = ROOT / "target/trmnl-x"
    app = (directory / "mintley-app.bin").read_bytes()
    table = (directory / "partition-table.bin").read_bytes()
    require(len(table) == 3072 and table[128:130] == b"\xeb\xeb"
            and md5(table[:128]).digest() == table[144:160], "Invalid partition table")
    entries = [struct.unpack_from("<HBBII16sI", table, i) for i in range(0, 128, 32)]
    expected = [(1, 2, NVS, 0x6000, b"nvs"), (1, 1, 0xf000, SECTOR, b"phy_init"),
                (0, 0, APP, FILES-APP, b"factory"), (1, 0x81, FILES, FILES_SIZE, b"apps")]
    require(all(magic == 0x50aa and flags == 0 for magic, *_, flags in entries)
            and [(kind, sub, start, size, name.rstrip(b"\0"))
                 for _, kind, sub, start, size, name, _ in entries] == expected,
            "Unexpected board partition layout")
    require(256 < len(app) <= FILES-APP and app[0] == 0xe9 and app[12:14] == S3
            and b"MINTLEY X READY" in app and app[23] == 1
            and sha256(app[:-32]).digest() == app[-32:], "Invalid Mintley board app")
    return table.ljust(SECTOR, b"\xff"), app


def write(esp, address, data):
    require(address >= TABLE and address % SECTOR == 0 and address + len(data) <= SIZE,
            "Write outside allowed region")
    region = {APP: "Mintley firmware", NVS: "stock firmware and files", TABLE: "partition table"}
    print(f"Transferring {region[address]} ({len(data):,} bytes). Keep USB connected.", flush=True)
    esptool.write_flash(esp, [(address, data)], compress=True, no_progress=False)
    print("Checking the device readback...", flush=True)
    require(same(esp, address, data), "Flash verification failed")
    print(f"Verified {region[address]}.", flush=True)


def install(esp, backup, apply):
    table, app = artifacts()
    require(same(esp, 0, backup), "Device changed since backup. Back up again first.")
    print("Verified original flash, Mintley image and partition layout.", flush=True)
    if not apply:
        return
    # Keep the original bootloader and switch the partition table only after
    # writing the app and checking the freshly erased data partitions.
    for offset, size in [(NVS, APP-NVS), (FILES, FILES_SIZE)]:
        esptool.erase_region(esp, offset, size)
        require(same(esp, offset, b"\xff" * size), "Data erase verification failed")
    write(esp, APP, app)
    write(esp, TABLE, table)
    require(same(esp, 0, backup[:TABLE]), "Bootloader changed unexpectedly")
    print("Installed and verified Mintley. Original bootloader preserved.", flush=True)


def restore(esp, backup, apply):
    require(len(backup) == SIZE and backup[0] == 0xe9 and backup[12:14] == S3
            and backup[TABLE:TABLE+2] == b"\xaa\x50", "Invalid X backup")
    print("Restore plan verified for this chip and its original bootloader.", flush=True)
    if not apply:
        return
    # Never rewrite the bootloader. Restore all stock settings, slots and
    # files, then select the restored table and verify the full 16 MiB.
    write(esp, NVS, backup[NVS:])
    write(esp, TABLE, backup[TABLE:NVS])
    require(same(esp, 0, backup), "Full stock readback checksum mismatch")
    print("Verified exact stock flash contents.", flush=True)


def update(esp, apply):
    table, app = artifacts()
    require(same(esp, TABLE, table), "Mintley partition table missing")
    if apply:
        # Compare both sides of the slot while still in the loader. Only
        # checksums cross USB, and no private data or digests are logged.
        def outside_slot():
            return (esp.flash_md5sum(0, APP), esp.flash_md5sum(FILES, SIZE - FILES))

        before = outside_slot()
        write(esp, APP, app)
        require(outside_slot() == before, "Flash outside the application slot changed")
        print("Verified application update. Data partitions unchanged.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("install", "restore", "update"))
    parser.add_argument("--port", required=True)
    parser.add_argument("--usb-reset", action="store_true", help="reset into the ROM over USB")
    parser.add_argument("--backup", type=Path)
    parser.add_argument("--apply", action="store_true", help="write flash and reboot")
    args = parser.parse_args()
    path = args.backup
    if path is None:
        candidates = list((ROOT / "recovery").glob("trmnl-x-*.dpapi"))
        require(len(candidates) == 1, "Select a verified backup with --backup")
        path = candidates[0]
    with connect(args.port, usb_reset=args.usb_reset) as esp:
        backup = load(path, device_id(esp))
        require(same(esp, 0, backup[:TABLE]), "Unexpected bootloader")
        if args.action == "restore":
            restore(esp, backup, args.apply)
        elif args.action == "update":
            update(esp, args.apply)
        else:
            install(esp, backup, args.apply)
        if args.apply:
            esptool.reset_chip(esp)
        else:
            print("Dry run complete. No flash sectors written.")


if __name__ == "__main__":
    main()
