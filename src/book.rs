//! The names Lichess gives to openings.
//!
//! `openings.tsv` comes from <https://github.com/lichess-org/chess-openings> (CC0). It is part of the format: a change
//! there changes what files say, so it needs a new version of the format.

use std::collections::HashMap;
use std::sync::LazyLock;

use cozy_chess::Board;

use crate::notation;

/// Openings are looked for in this many half-moves.
const LONGEST: usize = 40;

/// Code and name of an opening.
pub type Opening = (&'static str, &'static str);

static BOOK: LazyLock<HashMap<u64, Opening>> = LazyLock::new(|| {
    let mut book = HashMap::new();
    for line in include_str!("openings.tsv").lines() {
        let mut columns = line.split('\t');
        let (Some(code), Some(name), Some(moves)) = (columns.next(), columns.next(), columns.next()) else { continue };
        let mut board = Board::startpos();
        for word in moves.split(' ').filter(|word| !word.ends_with('.')) {
            let play = notation::read(&board, word).expect("the list of openings has legal moves");
            board.play_unchecked(play);
        }
        book.insert(board.hash_without_ep(), (code, name));
    }
    book
});

/// The opening that this position, reached after `halves` half-moves, belongs to.
pub fn opening(board: &Board, halves: usize) -> Option<Opening> {
    (halves <= LONGEST).then(|| BOOK.get(&board.hash_without_ep()).copied()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_ruy_lopez() {
        let mut board = Board::startpos();
        for m in ["e4", "e5", "Nf3", "Nc6", "Bb5"] {
            board.play_unchecked(notation::read(&board, m).unwrap());
        }
        assert_eq!(opening(&board, 5), Some(("C60", "Ruy Lopez")));
        assert_eq!(opening(&board, 41), None);
        assert!(BOOK.len() > 3000);
    }
}
