"""A tiny valid picture for tests that put an image in a deck."""

import struct
import zlib


def png_bytes(w=1, h=1):
    """A valid `w` x `h` PNG of solid red."""

    def chunk(kind, data):
        return (
            struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(b"".join(b"\x00" + b"\xff\x00\x00" * w for _ in range(h))))
        + chunk(b"IEND", b"")
    )
