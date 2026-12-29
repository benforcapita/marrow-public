"""Decode a PNG with zlib and compare it with raw RGBA bytes.

    python3 checks/decode_png.py picture.png picture.rgba

A second reader, written apart from the writer in eng-control, so a shared
mistake cannot hide. The capture test of the testing suite runs it.
"""

import struct
import sys
import zlib
from pathlib import Path


def decode(data):
    """Width, height and RGB rows. Fails on anything the writer never makes."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "signature"
    at, header, stream = 8, None, b""
    while at < len(data):
        length, name = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        checksum, = struct.unpack(">I", data[at + 8 + length:at + 12 + length])
        assert zlib.crc32(name + body) == checksum, f"checksum of {name}"
        at += 12 + length
        if name == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif name == b"IDAT":
            stream += body
    assert name == b"IEND", "the end"
    width, height, *form = header
    assert form == [8, 2, 0, 0, 0], "8-bit RGB"
    # zlib checks the Adler sum of the stream.
    rows = zlib.decompress(stream)
    step = width * 3 + 1
    assert len(rows) == step * height, "size"
    assert not any(rows[::step]), "rows without a filter"
    return width, height, b"".join(rows[row * step + 1:(row + 1) * step] for row in range(height))


def main(png, raw):
    width, height, rgb = decode(Path(png).read_bytes())
    rgba = Path(raw).read_bytes()
    assert len(rgba) == width * height * 4, "pixels"
    for channel in range(3):
        assert rgb[channel::3] == rgba[channel::4], f"channel {channel}"
    print(f"{width}x{height}")


if __name__ == "__main__":
    main(*sys.argv[1:])
