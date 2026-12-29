//! A Lichess game as numbers and words, and back to exactly the same text.

use std::io::Write;
use std::iter::Peekable;
use std::str::Split;

use cozy_chess::{Board, Move, Piece, Square};

use crate::notation;

/// The results a game may have, as PGN writes them.
pub const RESULTS: [&str; 4] = ["1-0", "0-1", "1/2-1/2", "*"];
/// The marks Lichess puts after bad or good moves.
pub const GLYPHS: [&str; 7] = ["", "?!", "?", "??", "!", "!!", "!?"];
/// Evaluation of a mate on the board. A mate in n is n below it, or n above the negative one.
pub const MATE: i32 = 1_000_000;
/// Longer games are kept as text.
pub const MOST_HALVES: usize = 1200;

/// How the file of a given year is written.
pub mod style {
    /// There is a `Date` tag besides `UTCDate`.
    pub const DATE: u8 = 1;
    /// There is a `Round` tag, always "-".
    pub const ROUND: u8 = 2;
    /// After a comment, the move of black gets its number again: "1... e5".
    pub const BLACK_NUMBERS: u8 = 4;
    /// Some moves name file and rank where the rank would do.
    pub const LONG_CLUES: u8 = 8;
}

/// A move of one player with its comments.
#[derive(Clone, Debug, PartialEq)]
pub struct Half {
    pub play: Move,
    /// Index in [`GLYPHS`].
    pub glyph: u8,
    /// In hundredths of a pawn, positive for white; see [`MATE`].
    pub eval: Option<i32>,
    /// Seconds left.
    pub clock: Option<u32>,
    /// Any other comment.
    pub note: Option<String>,
}

/// A game. Pairs are white, then black.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Game {
    pub event: String,
    /// The address without the eight letters of the game.
    pub site: String,
    pub id: [u8; 8],
    /// Seconds since 1970.
    pub time: i64,
    pub names: [String; 2],
    /// Index in [`RESULTS`].
    pub result: u8,
    /// Zero when unknown.
    pub ratings: [u32; 2],
    pub changes: [Option<i32>; 2],
    pub titles: [Option<String>; 2],
    pub eco: String,
    pub opening: String,
    pub control: String,
    pub termination: String,
    pub style: u8,
    /// A game without moves whose result has no space before it.
    pub tight: bool,
    pub halves: Vec<Half>,
}

/// Days since 1970 of a date of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year = year - era * 400;
    let day = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

/// The date that is some days after 1970 began.
fn date(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let days = days - era * 146_097;
    let year = (days - days / 1460 + days / 36_524 - days / 146_096) / 365;
    let days = days - (365 * year + year / 4 - year / 100);
    let month = (5 * days + 2) / 153;
    let day = days - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// Seconds of "h:mm:ss".
fn seconds(text: &str) -> Option<u32> {
    let mut parts = text.split(':').map(|part| part.parse::<u32>().ok());
    let (hours, minutes, seconds) = (parts.next()??, parts.next()??, parts.next()??);
    let fits = hours < 100_000 && minutes < 60 && seconds < 60 && parts.next().is_none();
    fits.then(|| hours * 3600 + minutes * 60 + seconds)
}

fn eval(text: &str) -> Option<i32> {
    if let Some(moves) = text.strip_prefix('#') {
        let n = moves.parse::<i32>().ok().filter(|n| n.abs() < 9999)?;
        Some(if moves.starts_with('-') { -MATE - n } else { MATE - n })
    } else {
        let pawns = text.parse::<f64>().ok().filter(|pawns| pawns.abs() < 5000.0)?;
        Some((pawns * 100.0).round() as i32)
    }
}

type Lines<'a> = Peekable<Split<'a, char>>;

/// The value of the next tag, if it has this name.
fn tag<'a>(lines: &mut Lines<'a>, name: &str) -> Option<&'a str> {
    let line = lines.peek()?;
    let value = line.strip_prefix('[')?.strip_prefix(name)?.strip_prefix(" \"")?.strip_suffix("\"]")?;
    lines.next();
    Some(value)
}

impl Game {
    /// Reads one game, only if it can be written back to exactly the same text.
    pub fn read(text: &str) -> Option<Self> {
        let mut game = Self::parse(text)?;
        for _ in 0..2 {
            let mut again = Vec::with_capacity(text.len() + 64);
            game.write(&mut again);
            if again == text.as_bytes() {
                return Some(game);
            }
            game.style ^= style::LONG_CLUES;
        }
        None
    }

    fn parse(text: &str) -> Option<Self> {
        let (head, body) = text.split_once("\n\n")?;
        let mut game = Self::parse_tags(&mut head.split('\n').peekable())?;
        game.parse_moves(body.trim_end_matches('\n'))?;
        game.tight = game.halves.is_empty() && !body.starts_with(' ');
        (game.halves.len() <= MOST_HALVES).then_some(game)
    }

    fn parse_tags(lines: &mut Lines) -> Option<Self> {
        let mut game = Self { event: tag(lines, "Event")?.into(), ..Self::default() };
        let site = tag(lines, "Site")?;
        let (site, id) = site.split_at_checked(site.len().checked_sub(8)?)?;
        game.site = site.into();
        game.id = id.as_bytes().try_into().ok().filter(|id: &[u8; 8]| id.iter().all(u8::is_ascii_alphanumeric))?;
        if tag(lines, "Date").is_some() {
            game.style |= style::DATE;
        }
        if tag(lines, "Round").is_some() {
            game.style |= style::ROUND;
        }
        game.names = [tag(lines, "White")?.into(), tag(lines, "Black")?.into()];
        let result = tag(lines, "Result")?;
        game.result = RESULTS.iter().position(|&r| r == result)? as u8;
        let mut date = tag(lines, "UTCDate")?.split('.').map(|part| part.parse::<i64>().ok().filter(|&n| n < 10_000));
        let day = days(date.next()??, date.next()??, date.next()??);
        game.time = day * 86_400 + i64::from(seconds(tag(lines, "UTCTime")?)?);
        for (rating, name) in game.ratings.iter_mut().zip(["WhiteElo", "BlackElo"]) {
            let text = tag(lines, name)?;
            *rating = if text == "?" { 0 } else { text.parse().ok().filter(|&r| r < 4096)? };
        }
        for (change, name) in game.changes.iter_mut().zip(["WhiteRatingDiff", "BlackRatingDiff"]) {
            if let Some(text) = tag(lines, name) {
                *change = Some(text.parse().ok().filter(|c: &i32| c.abs() < 10_000)?);
            }
        }
        for (title, name) in game.titles.iter_mut().zip(["WhiteTitle", "BlackTitle"]) {
            *title = tag(lines, name).map(Into::into);
        }
        game.eco = tag(lines, "ECO")?.into();
        game.opening = tag(lines, "Opening")?.into();
        game.control = tag(lines, "TimeControl")?.into();
        game.termination = tag(lines, "Termination")?.into();
        lines.next().is_none().then_some(game)
    }

    fn parse_moves(&mut self, text: &str) -> Option<()> {
        let mut board = Board::startpos();
        let mut words = text.split(' ');
        let mut in_comment = false;
        while let Some(word) = words.next() {
            match word {
                "" => {}
                "{" => {
                    let mut ahead = words.clone();
                    let first = ahead.next()?;
                    if first.starts_with("[%") {
                        in_comment = true;
                        continue;
                    }
                    let mut note = vec![first];
                    note.extend(ahead.by_ref().take_while(|&word| word != "}"));
                    let half = self.halves.last_mut()?;
                    if half.note.is_some() {
                        return None;
                    }
                    half.note = Some(note.join(" "));
                    words = ahead;
                }
                "}" => in_comment = false,
                "[%clk" => self.halves.last_mut()?.clock = Some(seconds(words.next()?.strip_suffix(']')?)?),
                "[%eval" => self.halves.last_mut()?.eval = Some(eval(words.next()?.strip_suffix(']')?)?),
                _ if in_comment => return None,
                _ if word.ends_with("...") => self.style |= style::BLACK_NUMBERS,
                _ if word.ends_with('.') || RESULTS.contains(&word) => {}
                _ => {
                    let end = word.find(['?', '!']).unwrap_or(word.len());
                    let glyph = GLYPHS.iter().position(|&glyph| glyph == &word[end..])? as u8;
                    let play = notation::read(&board, word)?;
                    board.play_unchecked(play);
                    self.halves.push(Half { play, glyph, eval: None, clock: None, note: None });
                }
            }
        }
        Some(())
    }

    /// Adds the text of the game to `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.write_tags(out).and_then(|()| self.write_moves(out)).expect("writing to memory does not fail");
    }

    fn write_tags(&self, out: &mut Vec<u8>) -> std::io::Result<()> {
        let (year, month, day) = date(self.time.div_euclid(86_400));
        let second = self.time.rem_euclid(86_400);
        let sides = ["White", "Black"];
        writeln!(out, "[Event \"{}\"]", self.event)?;
        writeln!(out, "[Site \"{}{}\"]", self.site, String::from_utf8_lossy(&self.id))?;
        if self.style & style::DATE != 0 {
            writeln!(out, "[Date \"{year:04}.{month:02}.{day:02}\"]")?;
        }
        if self.style & style::ROUND != 0 {
            writeln!(out, "[Round \"-\"]")?;
        }
        writeln!(out, "[White \"{}\"]\n[Black \"{}\"]", self.names[0], self.names[1])?;
        writeln!(out, "[Result \"{}\"]", RESULTS[usize::from(self.result)])?;
        writeln!(out, "[UTCDate \"{year:04}.{month:02}.{day:02}\"]")?;
        writeln!(out, "[UTCTime \"{:02}:{:02}:{:02}\"]", second / 3600, second / 60 % 60, second % 60)?;
        for (side, rating) in sides.iter().zip(self.ratings) {
            match rating {
                0 => writeln!(out, "[{side}Elo \"?\"]")?,
                _ => writeln!(out, "[{side}Elo \"{rating}\"]")?,
            }
        }
        for (side, change) in sides.iter().zip(self.changes) {
            if let Some(change) = change {
                writeln!(out, "[{side}RatingDiff \"{change:+}\"]")?;
            }
        }
        for (side, title) in sides.iter().zip(&self.titles) {
            if let Some(title) = title {
                writeln!(out, "[{side}Title \"{title}\"]")?;
            }
        }
        writeln!(out, "[ECO \"{}\"]\n[Opening \"{}\"]", self.eco, self.opening)?;
        writeln!(out, "[TimeControl \"{}\"]\n[Termination \"{}\"]\n", self.control, self.termination)
    }

    fn write_moves(&self, out: &mut Vec<u8>) -> std::io::Result<()> {
        let mut board = Board::startpos();
        let mut commented = true;
        for (i, half) in self.halves.iter().enumerate() {
            if i > 0 {
                out.push(b' ');
            }
            if i % 2 == 0 {
                write!(out, "{}. ", i / 2 + 1)?;
            } else if commented && self.style & style::BLACK_NUMBERS != 0 {
                write!(out, "{}... ", i / 2 + 1)?;
            }
            notation::write(&board, half.play, self.style & style::LONG_CLUES != 0, out);
            board.play_unchecked(half.play);
            if !board.checkers().is_empty() {
                out.push(if can_move(&board) { b'+' } else { b'#' });
            }
            out.extend_from_slice(GLYPHS[usize::from(half.glyph)].as_bytes());
            if let Some(note) = &half.note {
                write!(out, " {{ {note} }}")?;
            }
            let measured = half.eval.is_some() || half.clock.is_some();
            if measured {
                out.extend_from_slice(b" {");
                if let Some(eval) = half.eval {
                    write_eval(eval, out)?;
                }
                if let Some(clock) = half.clock {
                    write!(out, " [%clk {}:{:02}:{:02}]", clock / 3600, clock / 60 % 60, clock % 60)?;
                }
                out.extend_from_slice(b" }");
            }
            commented = measured || half.note.is_some();
        }
        let space = if self.tight { "" } else { " " };
        write!(out, "{space}{}\n\n", RESULTS[usize::from(self.result)])
    }
}

fn write_eval(eval: i32, out: &mut Vec<u8>) -> std::io::Result<()> {
    let size = eval.unsigned_abs();
    if size > MATE as u32 / 2 {
        let sign = if eval < 0 { "-" } else { "" };
        return write!(out, " [%eval #{sign}{}]", size.abs_diff(MATE as u32));
    }
    write!(out, " [%eval {}{}.", if eval < 0 { "-" } else { "" }, size / 100)?;
    if size.is_multiple_of(10) { write!(out, "{}]", size / 10 % 10) } else { write!(out, "{:02}]", size % 100) }
}

/// Whether the side to move has any legal move.
pub fn can_move(board: &Board) -> bool {
    board.generate_moves(|_| true)
}

/// The worth of the pieces of one side, in pawns.
pub fn worth(board: &Board, side: cozy_chess::Color) -> i32 {
    let pieces = [(Piece::Pawn, 1), (Piece::Knight, 3), (Piece::Bishop, 3), (Piece::Rook, 5), (Piece::Queen, 9)];
    pieces.iter().map(|&(piece, worth)| worth * board.colored_pieces(side, piece).len() as i32).sum()
}

/// A move that means nothing, for places that need one.
pub const NO_MOVE: Move = Move { from: Square::A1, to: Square::A1, promotion: None };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2024, 2, 29), 19_782);
        for day in (-1000..60_000).step_by(7) {
            let (y, m, d) = date(day);
            assert_eq!(days(y, m, d), day);
        }
    }

    #[test]
    fn evals() {
        for text in ["0.0", "0.17", "-0.17", "-0.05", "12.3", "-7.0", "#5", "#-12", "#0", "#-0"] {
            let mut out = Vec::new();
            write_eval(eval(text).unwrap(), &mut out).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), format!(" [%eval {text}]"));
        }
    }
}
