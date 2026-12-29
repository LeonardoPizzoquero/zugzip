//! Packs a piece of a file, cut between games. Each piece is packed alone, so they can be packed and read in any order.

use crate::coder::{Decoder, Encoder};
use crate::game::Game;
use crate::model::Model;

/// What a new game starts with, after the end of the one before.
const BORDER: &[u8] = b"\n\n[Event ";

/// A packed piece.
pub struct Packed {
    pub bytes: Vec<u8>,
    pub games: u64,
    /// Games, or pieces of text, that are not written like the others and were kept as text.
    pub odd: u64,
}

/// Where the last game in `text` starts, if there is one after the first byte.
pub fn last_start(text: &[u8]) -> Option<usize> {
    text.windows(BORDER.len()).rposition(|window| window == BORDER).map(|at| at + 2)
}

/// Splits text where games start.
fn split(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let border = std::str::from_utf8(BORDER).unwrap_or("");
        let end = rest.find(border).map_or(rest.len(), |at| at + 2);
        let (game, after) = rest.split_at(end);
        rest = after;
        Some(game)
    })
}

/// Packs text without zero bytes.
pub fn pack(text: &str) -> Packed {
    let mut model = Model::new(text.len());
    let mut coder = Encoder::new();
    let (mut games, mut odd) = (0, 0);
    for piece in split(text) {
        model.flag(&mut coder, 0, true);
        let game = Game::read(piece);
        model.flag(&mut coder, 1, game.is_some());
        if let Some(game) = game {
            model.game(&mut coder, &game);
            games += 1;
        } else {
            model.text(&mut coder, piece);
            odd += 1;
        }
    }
    model.flag(&mut coder, 0, false);
    Packed { bytes: coder.finish(), games, odd }
}

/// Gives back a text of `size` bytes, or nothing if `bytes` cannot be one.
pub fn unpack(bytes: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut model = Model::new(size);
    let mut coder = Decoder::new(bytes);
    let unused = Game::default();
    let mut text = Vec::new();
    while model.flag(&mut coder, 0, false) {
        if model.flag(&mut coder, 1, false) {
            let game = model.game(&mut coder, &unused);
            if model.broken() {
                return None;
            }
            game.write(&mut text);
        } else {
            text.extend_from_slice(model.text(&mut coder, "").as_bytes());
        }
        if model.broken() || text.len() > size {
            return None;
        }
    }
    (text.len() == size).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_where_games_start() {
        let parts = ["[Event \"a\"]\n\n1-0\n\n", "[Event \"b\"]\n\n\n\n", "[Event \"c\"]\n"];
        let text = parts.concat();
        let games: Vec<&str> = split(&text).collect();
        assert_eq!(games, parts);
        assert_eq!(last_start(text.as_bytes()), Some(parts[0].len() + parts[1].len()));
        assert_eq!(last_start(b"[Event \"a\"]"), None);
    }

    #[test]
    fn noise_never_panics() {
        let mut seed = 1u32;
        for size in [0, 1, 40, 400, 4000] {
            for _ in 0..40 {
                let bytes: Vec<u8> = (0..size)
                    .map(|_| {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (seed >> 16) as u8
                    })
                    .collect();
                unpack(&bytes, 20_000);
            }
        }
    }
}
