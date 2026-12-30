# AGENTS.md

Guidance for AI coding agents (and humans) working **on** this repository.
To **use** zugzip as a tool, read [`llms.txt`](llms.txt) and the [skill](skills/zugzip/SKILL.md).

## Project in one paragraph

zugzip packs Lichess game files (PGN) by guessing every value before coding it, and gives back exactly the same text. It is a Rust
library with a command and Python bindings.

## Checks (all must pass before a commit)

| Command | What it checks |
|---|---|
| `cargo fmt --all --check` | formatting |
| `cargo clippy --workspace --all-targets -- -D warnings` | lint |
| `cargo test --release` | tests, with made-up games; without `--release` they are slow |
| `pip install -e ".[dev]"` then `pytest` | Python tests; install again after a change in Rust |
| `ruff check . && ruff format --check . && mypy` | Python lint, formatting, types |

On Windows, set `CARGO_TARGET_DIR` to a short path if the linker cannot open a file.

## Layout

| Path | Contents |
|---|---|
| `src/lib.rs` | public API |
| `src/file.rs` | the file: blocks, checksums, threads |
| `src/zst.rs` | reads the `.zst` files of Lichess |
| `src/block.rs` | one block: splits text into games |
| `src/game.rs` | a game as numbers and words, and back to text |
| `src/notation.rs` | moves as PGN writes them |
| `src/book.rs`, `src/openings.tsv` | names of openings |
| `src/model.rs` | codes every value of a game |
| `src/moves.rs` | guesses the next move |
| `src/mix.rs` | guesses everything else |
| `src/coder.rs`, `src/float.rs` | range coder; `exp` and `ln` that are the same on every machine |
| `src/cli.rs` | the command |
| `python/` | bindings, Python API and their tests |
| `tests/files.rs` | whole files |
| `benchmarks/exam.py` | repeats the table of the README; downloads 30 MB |

## Conventions

- **Files made before must stay readable.** Any change in what is guessed, in a constant or in `openings.tsv` changes the format. The
  test `the_same_bytes_on_every_machine` fails when that happens. A new format needs a new version number in `file.rs`, and the old
  code must stay to read the old files.
- **Never return a wrong text.** What cannot be written back exactly is kept as text, and checksums decide when reading.
- **No math from the system in the model**: no `f32::exp`, `ln`, `powf` or `mul_add`. Only `+ - * /` and `sqrt`, which give the same
  bits everywhere. No order of a `HashMap` either.
- Bytes being read may be hostile: set `broken` instead of panicking.
- No real games in the repository: they have names of people. Tests make their own.
- English in code and documentation; `README.pt-BR.md` mirrors `README.md`. Conventional Commits.

## Definition of done

1. All checks pass. 2. New behaviour has tests; fixes have a regression test. 3. README (both languages), `llms.txt` and the skill are
updated if the command or the API changed.
