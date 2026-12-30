import io
import random
import subprocess
import sys

import chess
import chess.pgn
import pytest

import zugzip

GAMES = 60


def game(chance, number):
    """A made-up game, written the way Lichess writes them."""
    board, moves = chess.Board(), []
    clock = {chess.WHITE: 180, chess.BLACK: 180}
    while not board.is_game_over() and len(moves) < 60:
        move = chance.choice(list(board.legal_moves))
        turn = f"{board.fullmove_number}{'.' if board.turn else '...'}"
        clock[board.turn] -= chance.randrange(3)
        minutes, seconds = divmod(clock[board.turn], 60)
        moves.append(f"{turn} {board.san(move)} {{ [%clk 0:{minutes:02}:{seconds:02}] }}")
        board.push(move)
    tags = {
        "Event": "Rated Blitz game",
        "Site": f"https://lichess.org/{''.join(chance.choices('abcdefghijkXYZ0123456789', k=8))}",
        "Date": "2026.01.01",
        "Round": "-",
        "White": f"player{number % 7}",
        "Black": f"other{number % 5}",
        "Result": "1-0",
        "UTCDate": "2026.01.01",
        "UTCTime": f"00:{number % 60:02}:00",
        "WhiteElo": str(1500 + number),
        "BlackElo": str(1510 - number),
        "WhiteRatingDiff": "+5",
        "BlackRatingDiff": "-5",
        "ECO": "A00",
        "Opening": "Unknown",
        "TimeControl": "180+0",
        "Termination": "Normal",
    }
    head = "".join(f'[{name} "{value}"]\n' for name, value in tags.items())
    return f"{head}\n{' '.join(moves)} 1-0\n\n"


@pytest.fixture(scope="module")
def text():
    chance = random.Random(7)
    return "".join(game(chance, number) for number in range(GAMES)).encode()


@pytest.fixture
def pgn(tmp_path, text):
    path = tmp_path / "games.pgn"
    path.write_bytes(text)
    return path


@pytest.fixture
def many(tmp_path, text):
    """A file of several megabytes, for blocks of one megabyte."""
    whole = text * (4_000_000 // len(text))
    path = tmp_path / "many.pgn"
    path.write_bytes(whole)
    return path, whole


def test_bytes_come_back_the_same(text):
    packed = zugzip.pack(text)
    assert len(packed) < len(text) / 4
    assert zugzip.unpack(packed) == text


@pytest.mark.parametrize("data", [b"", b"no game here", bytes(range(256))])
def test_any_bytes_come_back_the_same(data):
    assert zugzip.unpack(zugzip.pack(data)) == data


@pytest.mark.parametrize("data", [b"", b"something else", b"\x28\xb5\x2f\xfd1234"])
def test_other_files_are_refused(data):
    with pytest.raises(ValueError, match="not a zugzip file"):
        zugzip.unpack(data)


def test_files_come_back_the_same(pgn, text):
    stats = zugzip.pack_file(pgn)
    packed = pgn.with_name("games.pgn.zug")
    assert stats == zugzip.Stats(len(text), packed.stat().st_size, GAMES, 0)
    back = pgn.with_name("back.pgn")
    assert zugzip.unpack_file(packed, back).text_bytes == len(text)
    assert back.read_bytes() == text


def test_a_file_is_replaced_only_when_asked(pgn, text):
    zugzip.pack_file(pgn)
    packed = pgn.with_name("games.pgn.zug")
    with pytest.raises(FileExistsError):
        zugzip.pack_file(pgn)
    with pytest.raises(FileExistsError):
        zugzip.unpack_file(packed)
    zugzip.pack_file(pgn, overwrite=True)
    zugzip.unpack_file(packed, overwrite=True)
    assert pgn.read_bytes() == text


def test_the_command_reads_what_python_packed(pgn, text):
    zugzip.pack_file(pgn)
    command = [sys.executable, "-m", "zugzip.cli", "unpack", "games.pgn.zug", "-o", "-"]
    assert subprocess.run(command, cwd=pgn.parent, capture_output=True, check=True).stdout == text
    assert subprocess.run([*command[:3], "nothing"], capture_output=True, check=False).returncode == 2


def test_progress_and_reading_over_many_blocks(many):
    path, whole = many
    told = []
    stats = zugzip.pack_file(path, block_mb=1, threads=3, progress=told.append)
    assert len(told) >= 3
    assert [t.text_bytes for t in told] == sorted(t.text_bytes for t in told)
    assert told[-1].games == stats.games
    packed = path.with_name("many.pgn.zug")
    with zugzip.open(packed, "rb") as file:
        assert file.read(1000) == whole[:1000]
        assert file.read() == whole[1000:]
        assert file.read() == b""
    with zugzip.open(packed) as file:
        assert sum(line.startswith("[White ") for line in file) == stats.games


def test_python_can_stop_the_work(many):
    path, _ = many

    def stop(stats):
        raise KeyError(stats.text_bytes)

    with pytest.raises(KeyError):
        zugzip.pack_file(path, block_mb=1, threads=1, check=False, progress=stop)
    assert [p.name for p in path.parent.iterdir()] == ["many.pgn"]


def test_closing_early(many):
    path, _ = many
    zugzip.pack_file(path, block_mb=1, check=False)
    file = zugzip.open(path.with_name("many.pgn.zug"), "rb", threads=1)
    assert len(file.read(10)) == 10
    file.close()
    with pytest.raises(ValueError, match="closed"):
        file.read(10)


def test_python_chess_reads_the_games(pgn, text):
    zugzip.pack_file(pgn)
    expected = io.StringIO(text.decode())
    with zugzip.open(pgn.with_name("games.pgn.zug")) as file:
        for _ in range(GAMES):
            assert str(chess.pgn.read_game(file)) == str(chess.pgn.read_game(expected))
        assert chess.pgn.read_game(file) is None


@pytest.mark.parametrize("cut", [0, 5, -1, -20])
def test_a_damaged_file_is_an_error(pgn, cut):
    zugzip.pack_file(pgn)
    packed = pgn.with_name("games.pgn.zug")
    packed.write_bytes(packed.read_bytes()[:cut])
    target = pgn.with_name("back.pgn")
    with pytest.raises(ValueError, match=r"zugzip file|damaged"):
        zugzip.unpack_file(packed, target)
    assert not list(pgn.parent.glob("back.pgn*"))
    with zugzip.open(packed, "rb") as file, pytest.raises(ValueError, match=r"zugzip file|damaged"):
        file.read()


def test_wrong_arguments(pgn):
    with pytest.raises(FileNotFoundError):
        zugzip.pack_file(pgn.with_name("missing.pgn"))
    with pytest.raises(FileNotFoundError):
        zugzip.open(pgn.with_name("missing.pgn.zug"))
    with pytest.raises(ValueError, match="block_mb"):
        zugzip.pack_file(pgn, block_mb=0)
    with pytest.raises(ValueError, match="where to save"):
        zugzip.unpack_file(pgn)
    with pytest.raises(ValueError, match="mode"):
        zugzip.open(pgn, "w")
