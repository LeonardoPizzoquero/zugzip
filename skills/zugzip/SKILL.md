---
name: zugzip
description: Pack or unpack Lichess PGN game files with zugzip (.zug), about four times smaller than the published .zst. Use when someone wants to archive or send files from database.lichess.org, or has a .zug file to open.
---

# zugzip

1. Pack: `zugzip pack FILE.pgn.zst` (or `.pgn`) saves `FILE.pgn.zug`. The original stays.
2. Unpack: `zugzip unpack FILE.pgn.zug` saves `FILE.pgn`. Exit code 0 means that the text is identical, checked by checksum.
3. Check without saving: `zugzip test FILE.pgn.zug`.
4. Read games in Python without saving: `zugzip.open("FILE.pgn.zug")` with `chess.pgn.read_game`. Install with `pip install zugzip`.

Before a large file, tell the person how long it takes: with 6 cores, about 90,000 games per minute to pack, 200,000 with
`--no-check` or to unpack. A whole month of recent years takes many hours. Unpacked text is about 7 times larger than the `.zst`: check
the free space, or read it without saving: `zugzip unpack FILE.pgn.zug -o - | ...`.

Do not promise the original `.zst` back: only the text inside is the same. PGN that is not from Lichess also
comes back identical, but is packed as plain text: slowly, and only a little smaller than `xz` makes it.
