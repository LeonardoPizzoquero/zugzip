"""Pack Lichess game files into about a quarter of the published size, and get back exactly the same text."""

from __future__ import annotations

import io
from collections.abc import Callable
from dataclasses import dataclass
from os import PathLike
from pathlib import Path
from typing import TYPE_CHECKING, BinaryIO, Literal, TextIO, cast, overload

from zugzip import _zugzip
from zugzip._zugzip import __version__, pack, unpack

if TYPE_CHECKING:
    from _typeshed import WriteableBuffer

__all__ = ["Stats", "__version__", "open", "pack", "pack_file", "unpack", "unpack_file"]


@dataclass(frozen=True)
class Stats:
    """What was packed or unpacked."""

    text_bytes: int
    packed_bytes: int
    games: int
    """Games packed as games. Zero when unpacking."""
    odd: int
    """Games or other pieces kept as plain text, which take more space. Zero when unpacking."""


def pack_file(  # noqa: PLR0913
    source: str | PathLike[str],
    target: str | PathLike[str] | None = None,
    *,
    threads: int = 0,
    block_mb: int = 64,
    check: bool = True,
    overwrite: bool = False,
    progress: Callable[[Stats], None] | None = None,
) -> Stats:
    """Pack a ``.pgn`` or ``.pgn.zst`` file of any size.

    Without ``target``, ``games.pgn`` and ``games.pgn.zst`` become ``games.pgn.zug``.

    :param threads: blocks at the same time; 0 for one per processor.
    :param block_mb: megabytes of text in each block, from 1 to 1024. More packs better and takes more memory.
    :param check: unpack each block after packing it and compare. It takes about half of the time.
    :param overwrite: replace the target if it exists.
    :param progress: called after each block with the numbers so far. An exception in it stops the work.
    :raises FileExistsError: the target exists and ``overwrite`` is false.
    """
    if not 1 <= block_mb <= 1024:
        raise ValueError("block_mb must be from 1 to 1024")
    source = Path(source)
    if target is None:
        text = source.with_suffix("") if source.suffix.lower() == ".zst" else source
        target = text.with_name(f"{text.name}.zug")
    return _convert(
        source, Path(target), overwrite, progress, packs=True, threads=threads, block_mb=block_mb, check=check
    )


def unpack_file(
    source: str | PathLike[str],
    target: str | PathLike[str] | None = None,
    *,
    threads: int = 0,
    overwrite: bool = False,
    progress: Callable[[Stats], None] | None = None,
) -> Stats:
    """Unpack a ``.zug`` file of any size. Without ``target``, ``games.pgn.zug`` becomes ``games.pgn``.

    The parameters are the ones of :func:`pack_file`.

    :raises ValueError: it is not a whole zugzip file. Nothing is left at the target.
    """
    source = Path(source)
    if target is None:
        if source.suffix.lower() != ".zug":
            raise ValueError("the name does not end in .zug: say where to save")
        target = source.with_suffix("")
    return _convert(source, Path(target), overwrite, progress, packs=False, threads=threads)


def _convert(  # noqa: PLR0913
    source: Path,
    target: Path,
    overwrite: bool,
    progress: Callable[[Stats], None] | None,
    *,
    packs: bool,
    threads: int,
    block_mb: int = 64,
    check: bool = True,
) -> Stats:
    if target.exists() and not overwrite:
        raise FileExistsError(f"{target} already exists")
    # The target takes its name only when it is whole.
    part = target.with_name(f"{target.name}.part")
    tell = None if progress is None else lambda numbers: progress(Stats(*numbers))
    try:
        stats = Stats(*_zugzip.convert(packs, source, part, threads, block_mb << 20, check, tell))
    except BaseException:
        part.unlink(missing_ok=True)
        raise
    part.replace(target)
    return stats


class _Text(io.RawIOBase):
    """The text of a packed file, for :class:`io.BufferedReader`."""

    def __init__(self, path: str | PathLike[str], threads: int) -> None:
        super().__init__()
        self._blocks = _zugzip.Blocks(path, threads)
        self._block = memoryview(b"")

    def readable(self) -> bool:
        return True

    def readinto(self, buffer: WriteableBuffer) -> int:
        while not self._block:
            block = self._blocks.next()
            if block is None:
                return 0
            self._block = memoryview(block)
        into = memoryview(buffer).cast("B")
        size = min(len(into), len(self._block))
        into[:size] = self._block[:size]
        self._block = self._block[size:]
        return size

    def close(self) -> None:
        if not self.closed and hasattr(self, "_blocks"):
            self._block = memoryview(b"")
            self._blocks.close()
        super().close()


@overload
def open(path: str | PathLike[str], mode: Literal["r", "rt"] = "r", *, threads: int = 0) -> TextIO: ...
@overload
def open(path: str | PathLike[str], mode: Literal["rb"], *, threads: int = 0) -> BinaryIO: ...
def open(path: str | PathLike[str], mode: str = "r", *, threads: int = 0) -> TextIO | BinaryIO:
    """Read the text of a ``.zug`` file without saving it, like :func:`gzip.open`.

    The result works with ``for line in file`` and with ``chess.pgn.read_game(file)``. Each thread holds one block in
    memory, usually 64 MB of text.

    :raises ValueError: while reading, if it is not a whole zugzip file.
    """
    if mode not in ("r", "rt", "rb"):
        raise ValueError(f"mode must be 'r', 'rt' or 'rb', not {mode!r}")
    file = io.BufferedReader(_Text(path, threads), 1 << 20)
    return cast(BinaryIO, file) if mode == "rb" else io.TextIOWrapper(file, encoding="utf-8", newline="")
