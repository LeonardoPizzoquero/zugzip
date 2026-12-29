//! Whole files, with made-up games written the way Lichess writes them.

use std::fmt::Write as _;
use std::path::PathBuf;

use cozy_chess::{Board, Color, GameStatus, Move, Piece};
use zugzip::{Error, Options, Stats, cli, pack, pack_stream, unpack, unpack_stream};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn of<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len())]
    }
}

/// The notation of a move, with clues found by trying: a second opinion on the one of the program.
fn san(board: &Board, m: Move) -> String {
    let me = board.side_to_move();
    let piece = board.piece_on(m.from).unwrap();
    let mut text = String::new();
    let takes = board.colors(!me).has(m.to) || piece == Piece::Pawn && m.from.file() != m.to.file();
    if board.colors(me).has(m.to) {
        text += if m.to.file() > m.from.file() { "O-O" } else { "O-O-O" };
    } else {
        let mut rivals = Vec::new();
        board.generate_moves(|moves| {
            rivals.extend(moves.into_iter().filter(|r| r.to == m.to && r.from != m.from && moves.piece == piece));
            false
        });
        if piece == Piece::Pawn {
            if takes {
                write!(text, "{}", m.from.file()).unwrap();
            }
        } else {
            text += &piece.to_string().to_uppercase();
            if !rivals.is_empty() {
                let file = rivals.iter().any(|r| r.from.file() == m.from.file());
                let rank = rivals.iter().any(|r| r.from.rank() == m.from.rank());
                match (file, rank) {
                    (false, _) => write!(text, "{}", m.from.file()).unwrap(),
                    (true, false) => write!(text, "{}", m.from.rank()).unwrap(),
                    (true, true) => write!(text, "{}", m.from).unwrap(),
                }
            }
        }
        if takes {
            text.push('x');
        }
        write!(text, "{}", m.to).unwrap();
        if let Some(piece) = m.promotion {
            write!(text, "={}", piece.to_string().to_uppercase()).unwrap();
        }
    }
    let mut after = board.clone();
    after.play(m);
    if !after.checkers().is_empty() {
        text.push(if after.status() == GameStatus::Won { '#' } else { '+' });
    }
    text
}

/// One made-up game.
fn game(random: &mut Random, number: usize) -> String {
    let speed = random.of(&["Bullet 60+0", "Blitz 180+2", "Rapid 600+0", "Correspondence -"]);
    let (speed, control) = speed.split_once(' ').unwrap();
    let id: String = (0..8).map(|_| b"0123abcXYZ"[random.below(10)] as char).collect();
    let names = [format!("made_up_{}", random.below(40)), format!("Made-Up-{}", random.below(400))];
    let result = random.of(&["1-0", "0-1", "1/2-1/2", "*"]);
    let mut text = format!(
        "[Event \"Rated {speed} game\"]\n[Site \"https://lichess.org/{id}\"]\n[Date \"2024.02.29\"]\n[Round \"-\"]\n\
         [White \"{}\"]\n[Black \"{}\"]\n[Result \"{result}\"]\n[UTCDate \"2024.02.29\"]\n[UTCTime \"{:02}:{:02}:{:02}\"]\n",
        names[0],
        names[1],
        number / 3600,
        number / 60 % 60,
        number % 60
    );
    let rating =
        |random: &mut Random| if random.one_in(30) { "?".into() } else { (600 + random.below(2400)).to_string() };
    writeln!(text, "[WhiteElo \"{}\"]\n[BlackElo \"{}\"]", rating(random), rating(random)).unwrap();
    if !random.one_in(20) {
        writeln!(text, "[WhiteRatingDiff \"{:+}\"]", random.below(30) as i32 - 15).unwrap();
        writeln!(text, "[BlackRatingDiff \"{:+}\"]", random.below(30) as i32 - 15).unwrap();
    }
    if random.one_in(10) {
        text += "[BlackTitle \"WFM\"]\n";
    }
    let ending = random.of(&["Normal", "Time forfeit", "Abandoned"]);
    writeln!(text, "[ECO \"A00\"]\n[Opening \"Made-up: Opening, {}\"]", random.below(9)).unwrap();
    writeln!(text, "[TimeControl \"{control}\"]\n[Termination \"{ending}\"]\n").unwrap();

    let mut board = Board::default();
    let (evals, clocks) = (random.one_in(3), control != "-");
    let mut left = [600i32; 2];
    let length = if random.one_in(15) { 0 } else { random.below(240) };
    for ply in 0..length {
        let mut moves = Vec::new();
        board.generate_moves(|set| {
            moves.extend(set);
            false
        });
        if moves.is_empty() {
            break;
        }
        let m = moves[random.below(moves.len())];
        let black = board.side_to_move() == Color::Black;
        if !black {
            write!(text, "{}. ", ply / 2 + 1).unwrap();
        } else if evals || clocks {
            write!(text, "{}... ", ply / 2 + 1).unwrap();
        }
        text += &san(&board, m);
        board.play(m);
        if evals {
            text += random.of(&["", "", "", "?!", "?", "??"]);
        }
        if evals || clocks {
            text += " {";
            if evals && random.one_in(12) {
                write!(text, " [%eval #{}]", random.below(20) as i32 - 10).unwrap();
            } else if evals {
                let cents = random.below(900) as i32 - 450;
                let digits = if cents % 10 == 0 { 1 } else { 2 };
                write!(text, " [%eval {:.digits$}]", f64::from(cents) / 100.0).unwrap();
            }
            if clocks {
                let left = &mut left[usize::from(black)];
                *left = (*left - random.below(9) as i32 + 2).max(0);
                write!(text, " [%clk 0:{:02}:{:02}]", *left / 60, *left % 60).unwrap();
            }
            text += " }";
        }
        text.push(' ');
    }
    if text.ends_with("\n\n") {
        text.push(' ');
    }
    text + result + "\n\n"
}

fn games(seed: u64, count: usize) -> String {
    let mut random = Random(seed);
    (0..count).map(|number| game(&mut random, number)).collect()
}

fn pack_with(text: &[u8], options: &Options) -> (Vec<u8>, Stats) {
    let mut packed = Vec::new();
    let stats = pack_stream(text, &mut packed, options, |_| {}).unwrap();
    assert_eq!(stats.packed_bytes, packed.len() as u64);
    assert_eq!(stats.text_bytes, text.len() as u64);
    (packed, stats)
}

#[test]
fn games_come_back() {
    let text = games(1, 300);
    let (packed, stats) = pack_with(text.as_bytes(), &Options { check: false, ..Options::default() });
    assert_eq!((stats.games, stats.odd), (300, 0), "every made-up game is understood");
    assert!(packed.len() * 5 < text.len(), "{} of {}", packed.len(), text.len());
    assert!(unpack(&packed).unwrap() == text.as_bytes());
}

#[test]
fn the_same_bytes_on_every_machine() {
    let packed = pack(games(2, 120).as_bytes());
    let mut sum = 0xCBF2_9CE4_8422_2325u64;
    for &byte in &packed {
        sum = (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
    }
    // If this changes, files made before cannot be read any more: the format needs a new version.
    assert_eq!((packed.len(), sum), (21_773, 17_452_804_574_254_896_716));
}

#[test]
fn blocks_and_threads_do_not_matter() {
    let text = games(3, 60);
    let sizes = [20_000, 50_000];
    for block_size in sizes {
        let one = pack_with(text.as_bytes(), &Options { threads: 1, block_size, check: true }).0;
        let many = pack_with(text.as_bytes(), &Options { threads: 5, block_size, check: true }).0;
        assert!(one == many);
        assert!(unpack(&one).unwrap() == text.as_bytes());
    }
}

#[test]
fn odd_text_comes_back() {
    let good = games(4, 3);
    let cases = [
        String::new(),
        "x".into(),
        "\n\n[Event \n\n[Event ".into(),
        "José jogou 1. e4 e5 \u{1F600}\n".repeat(30),
        "zero \0 inside".into(),
        good.replace("[Round \"-\"]", "[Round \"3\"]"),
        good.replace("1. ", "1.  "),
        good.replace("\n\n[Event", "\n\n\n[Event"),
        good.replace("[Termination", "[Variant \"Atomic\"]\n[Termination"),
        good.replace("\n", "\r\n"),
        good.trim_end().into(),
        good[..good.len() / 2].into(),
        good[good.len() / 3..].into(),
        "[Event \"a\"]\n[Site \"https://lichess.org/\u{e9}234567\"]\n\n 1-0\n\n".into(),
    ];
    for text in cases {
        for block_size in [16, 3000, 1 << 20] {
            if text.len() / block_size > 10 {
                continue; // every block takes a while to set up
            }
            let options = Options { block_size, ..Options::default() };
            let packed = pack_with(text.as_bytes(), &options).0;
            assert!(unpack(&packed).unwrap() == text.as_bytes(), "{block_size}: {text:.60}");
            assert!(packed.len() < text.len() + 100 + text.len() / block_size * 60);
        }
    }
    let bytes: Vec<u8> = (0..5000u32).map(|i| ((i * i) >> 3) as u8).collect();
    assert!(unpack(&pack(&bytes)).unwrap() == bytes);
}

#[test]
fn damage_is_noticed() {
    let text = games(5, 8);
    let (packed, _) = pack_with(text.as_bytes(), &Options { block_size: 10_000, ..Options::default() });
    for at in (0..packed.len()).step_by(packed.len() / 90) {
        let mut changed = packed.clone();
        changed[at] ^= 0x10;
        assert!(unpack(&changed).is_err(), "changed byte {at}");
        assert!(unpack(&packed[..at]).is_err(), "cut at {at}");
    }
    assert!(unpack(&[&packed[..], b"x"].concat()).is_err());
    assert!(matches!(unpack(b"[Event \"x\"]"), Err(Error::NotZugzip)));
    let mut newer = packed;
    newer[7] = 9;
    assert!(matches!(unpack(&newer), Err(Error::Version(9))));
}

#[test]
fn failed_writes_end_the_work() {
    struct Full(usize);
    impl std::io::Write for Full {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.checked_sub(bytes.len()).ok_or(std::io::ErrorKind::StorageFull)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let text = games(6, 40);
    let options = Options { threads: 3, block_size: 5_000, check: false };
    let packed = pack_with(text.as_bytes(), &options).0;
    assert!(matches!(pack_stream(text.as_bytes(), &mut Full(3000), &options, |_| {}), Err(Error::Io(_))));
    assert!(matches!(unpack_stream(&packed[..], &mut Full(9000), &options, |_| {}), Err(Error::Io(_))));
}

/// Runs the command; gives its exit code and what it said.
fn run(arguments: &[&str]) -> (u8, String, String) {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let code = cli::run(arguments.iter().map(ToString::to_string), &mut out, &mut errors);
    (code, String::from_utf8_lossy(&out).into(), String::from_utf8_lossy(&errors).into())
}

#[test]
fn command() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("command");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = |name: &str| folder.join(name).to_str().unwrap().to_string();
    let text = games(7, 20);
    let zst = ruzstd::encoding::compress_to_vec(text.as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
    std::fs::write(path("a.pgn.zst"), zst).unwrap();

    let (code, _, said) = run(&["pack", &path("a.pgn.zst"), "-t", "2", "-b", "1"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("20 games") && !said.contains("kept as text"), "{said}");
    assert_eq!(run(&["test", &path("a.pgn.zug")]).0, 0);
    assert_eq!(run(&["unpack", &path("a.pgn.zug"), "-q"]), (0, String::new(), String::new()));
    assert!(std::fs::read(path("a.pgn")).unwrap() == text.as_bytes());
    assert!(run(&["unpack", &path("a.pgn.zug"), "-o", "-"]).1 == text);

    let (code, _, said) = run(&["unpack", &path("a.pgn.zug")]);
    assert!(code == 1 && said.contains("--force"), "{said}");
    assert_eq!(run(&["unpack", &path("a.pgn.zug"), "--force"]).0, 0);
    std::fs::write(path("bad.zug"), b"ZUGZIP\0\x01\x01").unwrap();
    let (code, _, said) = run(&["unpack", &path("bad.zug")]);
    assert!(code == 1 && said.contains("damaged"), "{said}");
    let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["a.pgn", "a.pgn.zst", "a.pgn.zug", "bad.zug"], "no draft is left behind");

    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let (code, _, said) = run(&["pack", &path("a.pgn"), "-o", nowhere]);
    assert_eq!(code, 0, "{said}");
    assert!(!std::fs::metadata(nowhere).is_ok_and(|found| found.is_file()), "the device is still a device");

    assert!(run(&["--help"]).1.contains("Usage"));
    assert!(run(&["-V"]).1.starts_with("zugzip "));
    for wrong in [&[][..], &["eat"], &["pack", "a", "b"], &["pack", "a", "-b", "0"], &["pack", "a", "--fast"]] {
        assert_eq!(run(wrong).0, 2, "{wrong:?}");
    }
    assert_eq!(run(&["pack"]).0, 1);
    assert_eq!(run(&["unpack", &path("a.pgn")]).0, 1);
}
