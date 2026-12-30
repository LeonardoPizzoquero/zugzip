from collections.abc import Callable
from os import PathLike

__version__: str

_Numbers = tuple[int, int, int, int]

def pack(data: bytes) -> bytes:
    """Pack text held in memory."""

def unpack(data: bytes) -> bytes:
    """Unpack a file held in memory."""

def convert(
    packs: bool,
    source: str | PathLike[str],
    target: str | PathLike[str],
    threads: int,
    block_size: int,
    check: bool,
    progress: Callable[[_Numbers], None] | None,
) -> _Numbers: ...

class Blocks:
    def __new__(cls, path: str | PathLike[str], threads: int) -> Blocks: ...
    def next(self) -> bytes | None: ...
    def close(self) -> None: ...

def run_cli(arguments: list[str]) -> int: ...
