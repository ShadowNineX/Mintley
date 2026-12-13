"""Read the X's full flash into a verified, Windows user-encrypted recovery file."""
import argparse
import ctypes
from ctypes import wintypes
from datetime import datetime, timezone
from hashlib import md5, sha256
from pathlib import Path
import struct
import sys

import esptool
from serial.tools import list_ports

SIZE = 16 * 1024 * 1024
TABLE = 0x8000
HEADER = b"Mintley X backup\x01"


class Blob(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("data", ctypes.c_void_p)]


def protect(data, *, decrypt=False):
    """Use the current Windows user's DPAPI key. Never stage unencrypted bytes on disk."""
    crypt = ctypes.WinDLL("crypt32", use_last_error=True)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    function = crypt.CryptUnprotectData if decrypt else crypt.CryptProtectData
    function.argtypes = [ctypes.POINTER(Blob), *([ctypes.c_void_p] * 4),
                         wintypes.DWORD, ctypes.POINTER(Blob)]
    function.restype = wintypes.BOOL
    kernel.LocalFree.argtypes = [ctypes.c_void_p]
    kernel.LocalFree.restype = ctypes.c_void_p
    raw = ctypes.c_char_p(data)
    source = Blob(len(data), ctypes.cast(raw, ctypes.c_void_p))
    result = Blob()
    if not function(ctypes.byref(source), None, None, None, None, 1, ctypes.byref(result)):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        return ctypes.string_at(result.data, result.size)
    finally:
        ctypes.memset(result.data, 0, result.size)
        kernel.LocalFree(result.data)


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def connect(port, *, usb_reset=False):
    devices = [p for p in list_ports.comports() if p.device == port]
    require(len(devices) == 1 and (devices[0].vid, devices[0].pid) == (0x303A, 0x1001),
            "Expected native Espressif USB Serial/JTAG")
    mode = "usb-reset" if usb_reset else "no-reset"
    esp = esptool.detect_chip(port, connect_mode=mode, connect_attempts=2)
    require(esp.CHIP_NAME == "ESP32-S3", "Unexpected MCU")
    require(not esp.secure_download_mode and not esp.get_secure_boot_enabled()
            and not esp.get_flash_encryption_enabled(), "Protected device")
    if not esp.IS_STUB:
        esp = esptool.run_stub(esp)
    esptool.attach_flash(esp)
    require((esp.flash_id() >> 16) & 0xFF == 0x18, "Expected 16 MiB flash")
    return esp


def read_image(esp):
    image = esptool.read_flash(esp, 0, SIZE, no_progress=True)
    require(len(image) == SIZE, "Incomplete flash read")
    require(md5(image).hexdigest() == esp.flash_md5sum(0, SIZE), "Device checksum mismatch")
    return image


def device_id(esp):
    return sha256(bytes(esp.read_mac())).digest()


def load(path, device):
    data = protect(path.read_bytes(), decrypt=True)
    require(data.startswith(HEADER + device), "Backup belongs to a different device")
    image = data[len(HEADER) + 64:]
    require(len(image) == SIZE and sha256(image).digest() == data[len(HEADER)+32:len(HEADER)+64],
            "Corrupt backup")
    return image


def save(image, device):
    root = Path(__file__).resolve().parents[2] / "recovery"
    root.mkdir(exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    path = root / f"trmnl-x-{stamp}.dpapi"
    encrypted = protect(HEADER + device + sha256(image).digest() + image)
    with path.open("xb") as file:
        file.write(encrypted)
    require(load(path, device) == image, "Backup verification failed")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    parser.add_argument("--usb-reset", action="store_true", help="reset into the ROM over USB")
    args = parser.parse_args()
    require(sys.platform == "win32", "Windows DPAPI is required")
    with connect(args.port, usb_reset=args.usb_reset) as esp:
        device = device_id(esp)
        image = read_image(esp)
    path = save(image, device)
    print(f"Verified {SIZE} bytes against device MD5 and DPAPI readback: {path.name}")
    reference = Path(__file__).resolve().parents[2] / "target/recovery/trmnl-x-FW1.8.21.bin"
    if reference.is_file():
        stock = reference.read_bytes()
        print("Stock partition table matches:", image[TABLE:TABLE+4096] == stock[TABLE:TABLE+4096])
        print("Stock bootloader matches:", image[:TABLE] == stock[:TABLE])
    for offset in (0x20000, 0x320000):
        print(f"OTA slot at {offset:#x}:",
              "stock X 1.8.21" if image[offset+48:offset+56] == b"v1.8.21\x00"
              else "empty" if image[offset:offset+4096] == b"\xff"*4096 else "other")
    for offset in (0x13000, 0x14000):
        print("OTA sequence:", struct.unpack_from("<I", image, offset)[0])
    print("Unused flash tail is blank:", image[0xfcb000:] == b"\xff"*(SIZE-0xfcb000))


if __name__ == "__main__":
    main()
