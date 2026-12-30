# zugzip

[![ci](https://github.com/LeonardoPizzoquero/zugzip/actions/workflows/ci.yml/badge.svg)](https://github.com/LeonardoPizzoquero/zugzip/actions/workflows/ci.yml)

Packs the game files that [Lichess publishes](https://database.lichess.org) into about a quarter of their size, and gives back exactly the same text.

*[Português](README.pt-BR.md)*

```console
$ zugzip pack games.pgn -b 22
134.2 MB of text -> 4.5 MB in 39.8 s: 59012 games, 5 pieces kept as text

$ zugzip unpack games.pgn.zug
4.5 MB -> 134.2 MB of text in 16.9 s, checksums right
```

It plays through every game and guesses each move, each clock and each evaluation before reading it. What was guessed well takes
almost no space.

## Results

Three pieces from the middle of months that were not used to build the program, opened once, after it was finished. The sizes are of
real files, and each one was unpacked and compared with the original:

| Month | Games | Text | Published (`.zst`) | `zstd -22 --long` | `xz -9e` | **zugzip** | Smaller than published |
|---|---|---|---|---|---|---|---|
| 2018-05 | 15,647 | 33,554,432 | 4,716,717 | 4,561,837 | 4,310,516 | **1,121,154** | 76.2% |
| 2023-09 | 29,090 | 67,108,864 | 9,378,848 | 8,809,443 | 8,221,700 | **2,082,018** | 77.8% |
| 2026-08 | 14,279 | 33,554,432 | 4,748,198 | 4,626,006 | 4,311,156 | **1,103,903** | 76.8% |

`python benchmarks/exam.py` repeats it.

| On a Ryzen 5 3500X, 6 threads | Games per minute |
|---|---|
| Pack, `--no-check` | 216,000 |
| Pack | 89,000 |
| Unpack | 209,000 |

A month of 2026 has about 94 million games and 30 GB. By these numbers, which were measured on pieces and not on a whole month, it
would take about 7 GB, 7 to 8 hours to unpack and 18 to pack.

## Limits

- **It is slow.** `zstd` unpacks the same games about a hundred times faster. zugzip is for keeping and sending files, not for reading
  them every day.
- **Unpack gives the text**, `.pgn`. Compressing it again with `zstd` may not give the same `.zst` that Lichess published.
- Only standard chess from Lichess packs this well. Variants, games from a position and PGN from other places come back
  identical too, but are kept as plain text, which is slower and takes much more space (in one test, 21% less than `xz -9e`).
- There is no search and no direct access to one game: the smallest thing to unpack is a block of 64 MB of text.
- Up to 900 MB of memory with 6 threads. `-b 16` takes less and packs a little worse.

## Install

```sh
pip install zugzip          # or: uvx zugzip pack games.pgn.zst
```

The [releases](https://github.com/LeonardoPizzoquero/zugzip/releases) have the program alone, without Python, for Windows, Linux and
macOS. With Rust 1.88 or newer: `cargo install --git https://github.com/LeonardoPizzoquero/zugzip`.

## Use

```sh
zugzip pack games.pgn.zst         # games.pgn.zug; reads .pgn and .pgn.zst
zugzip unpack games.pgn.zug       # games.pgn
zugzip test games.pgn.zug         # checks the file without saving anything
zugzip unpack games.pgn.zug -o - | grep "Queen's Gambit"
```

`pack` unpacks every block and compares it before going on; `--no-check` skips that and takes half of the time. `zugzip --help` lists
the rest.

From Python, a packed file opens like a text file, without saving the text. It works with
[python-chess](https://python-chess.readthedocs.io):

```python
import chess.pgn
import zugzip

zugzip.pack_file("games.pgn.zst")  # games.pgn.zug

with zugzip.open("games.pgn.zug") as file:
    while game := chess.pgn.read_game(file):
        print(game.headers["Opening"])
```

`unpack_file` saves the text, and `pack` and `unpack` work on bytes in memory. Long jobs can report with `progress=`.

As a Rust library:

```rust
let packed = zugzip::pack(&text);
assert_eq!(zugzip::unpack(&packed)?, text);
```

`pack_stream` and `unpack_stream` work on files of any size.

## How it works

1. **Moves, 33% of the packed file.** Only legal moves are considered, about 30 in most positions. Each gets a score from 21 things
   that can be said about it: what it takes, whether it would be taken back, whether it gives check, how far it is from the last move.
   The weights start at zero and learn after every move. In the opening, a memory of positions knows what was played there before.
   This takes about 3 bits for each move.
2. **Clocks, 34%.** The time spent is guessed from the last moves of both players, the time left, and how surprising the move was: an
   obvious reply is fast.
3. **Names, ratings, evaluations, results.** Small memories vote on each yes/no question, and learn whom to trust. Rating changes
   follow from the ratings and the result. Openings follow from the moves and [the list of Lichess](https://github.com/lichess-org/chess-openings).
4. **Game addresses, 8%.** They are random letters: nothing can be guessed.
5. A range coder turns all of it into bytes. All arithmetic gives the same bits on every machine, so a file packed on one can be
   unpacked on any other.
6. A game that would not come back exactly the same is kept as text. Each block has checksums of its data and of its text.

The shares are from a sample of November 2026 used in development.

## Related work

- [lichess-org/compression](https://github.com/lichess-org/compression) packs the moves and clocks in the database of Lichess. It can open
  a single game, which zugzip cannot.
- [This post](https://lichess.org/forum/community-blog-discussions/ublog-YgugQc42) and [Aix](https://thomasd.be/2026/02/01/aix-storing-querying-chess-games.html)
  report 3.7 and 4.6 bits for each move with other methods. Different games, so not a comparison.
- [JDM](https://github.com/jhd3197/JDM) packs collections of tournament games. Not compared.

The games are from the [Lichess open database](https://database.lichess.org), CC0. zugzip is not made by Lichess.

The name joins *zugzwang*, when any move makes your position worse, and *zip*.

MIT license.
