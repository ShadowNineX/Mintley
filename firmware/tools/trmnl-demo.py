"""Serve a sample TRMNL playlist to the ESP32-S3 emulator over loopback."""

import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
import zlib


def demo_screen(page):
    width, height = 1872, 1404
    pixels = bytearray(b"\xff") * ((width + 1) * height)
    segments = (
        (0, 0, 1, 0, 0, 1, 0),
        (1, 0, 1, 1, 1, 0, 1),
        (1, 0, 1, 1, 0, 1, 1),
    )[page]
    # Each row starts with PNG's unfiltered-scanline marker.
    for row in range(height):
        pixels[row * (width + 1)] = 0

    def rect(x, y, w, h, shade):
        line = bytes([shade]) * w
        for row in range(y, y + h):
            start = row * (width + 1) + x + 1
            pixels[start:start + w] = line

    rect(0, 0, width, 10, 0)
    rect(0, height - 10, width, 10, 0)
    for active, (x, y, w, h) in zip(segments, (
        (44, 0, 246, 40), (0, 44, 40, 246), (294, 44, 40, 246), (44, 294, 246, 40),
        (0, 338, 40, 246), (294, 338, 40, 246), (44, 588, 246, 40),
    )):
        if active:
            rect(769 + x, 350 + y, w, h, 0)
    for index in range(16):
        rect(424 + index * 64, 1070, 64, 54, index * 17)

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")


class Playlist(BaseHTTPRequestHandler):
    screens = tuple(demo_screen(page) for page in range(3))
    next_page = 0

    def do_GET(self):
        if self.path == "/api/display":
            page = Playlist.next_page
            Playlist.next_page = (page + 1) % len(self.screens)
            body = json.dumps({
                "status": 0,
                "filename": f"demo-{page}.png",
                "image_url": f"http://10.0.2.1:{self.server.server_port}/screen-{page}.png",
                "refresh_rate": 30,
            }).encode()
            self.respond("application/json", body)
            return
        for index, screen in enumerate(self.screens):
            if self.path == f"/screen-{index}.png":
                self.respond("image/png", screen)
                return
        self.send_error(404)

    def respond(self, content_type, body):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, _format, *_args):
        pass


if __name__ == "__main__":
    runner = Path(__file__).resolve().parents[1] / "run.sh"
    output = runner.parent.parent / "target" / "esp32s3"
    output.mkdir(parents=True, exist_ok=True)
    with HTTPServer(("127.0.0.1", 0), Playlist) as server:
        server_thread = threading.Thread(target=server.serve_forever)
        server_thread.start()
        try:
            with tempfile.TemporaryDirectory(prefix="trmnl-demo-", dir=output) as temp:
                status = subprocess.call(
                    ["bash", str(runner), *sys.argv[1:]],
                    env={
                        **os.environ,
                        "MINTLEY_TRMNL_DEMO_PORT": str(server.server_port),
                        "MINTLEY_ESP_STATE": str(Path(temp) / "nvs.bin"),
                    },
                )
        finally:
            server.shutdown()
            server_thread.join()
    sys.exit(status)
