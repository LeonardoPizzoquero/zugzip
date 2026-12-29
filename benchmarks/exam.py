"""Repeats the final exam of the README: `python benchmarks/exam.py path/to/zugzip`. Needs `pip install zstandard`.

Downloads about 30 MB: a range of 10 MB from the middle of three months of https://database.lichess.org, cut to whole
zstd frames. The text is taken with another zstd reader, not the one inside zugzip, and compared with what comes back.
Files stay in the current folder.
"""

import struct
import subprocess
import sys
import urllib.request
from pathlib import Path

import zstandard

MONTHS = ["2018-05", "2023-09", "2026-08"]
SIZE = 10_000_000
NOTE = b"\x50\x2a\x4d\x18\x04\x00\x00\x00"  # before each frame, with the size of the frame


def fetch(month: str) -> tuple[Path, bytes]:
    url = f"https://database.lichess.org/standard/lichess_db_standard_rated_{month}.pgn.zst"
    with urllib.request.urlopen(urllib.request.Request(url, method="HEAD")) as answer:
        start = int(answer.headers["Content-Length"]) // 2 - SIZE // 2
    request = urllib.request.Request(url, headers={"Range": f"bytes={start}-{start + SIZE - 1}"})
    with urllib.request.urlopen(request) as answer:
        data = answer.read()
    begin = end = data.index(NOTE)
    text = b""
    while data[end : end + 8] == NOTE and end + 12 <= len(data):
        (size,) = struct.unpack("<I", data[end + 8 : end + 12])
        if end + 12 + size > len(data):
            break
        frame = data[end + 12 : end + 12 + size]
        text += zstandard.ZstdDecompressor().decompressobj().decompress(frame)
        end += 12 + size
    path = Path(f"{month}.pgn.zst")
    path.write_bytes(data[begin:end])
    return path, text


def main() -> None:
    zugzip = sys.argv[1] if len(sys.argv) > 1 else "zugzip"
    for month in MONTHS:
        path, text = fetch(month)
        packed, back = Path(f"{month}.pgn.zug"), Path(f"{month}.back.pgn")
        subprocess.run([zugzip, "pack", path, "-f", "-q"], check=True)
        subprocess.run([zugzip, "unpack", packed, "-f", "-q", "-o", back], check=True)
        published, size = path.stat().st_size, packed.stat().st_size
        same = "identical" if back.read_bytes() == text else "DIFFERENT"
        games = text.count(b"[Event ")
        print(f"{month}: {games} games, {published} -> {size} bytes, {1 - size / published:.1%} smaller, {same}")


if __name__ == "__main__":
    main()
