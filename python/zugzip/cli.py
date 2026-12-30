"""The ``zugzip`` command. The Rust library does the work."""

from __future__ import annotations

import sys

from zugzip._zugzip import run_cli


def main() -> int:
    return run_cli(sys.argv[1:])


if __name__ == "__main__":
    sys.exit(main())
