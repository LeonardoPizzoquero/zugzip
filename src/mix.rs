//! Everything that is not a move, as yes/no questions answered by several small memories that vote.
//!
//! Each question comes with up to [`VOTES`] contexts. For each context a memory keeps how often the answer was yes. The
//! votes are added in log-odds, with weights that are learned for each question.

use crate::coder::{Coder, ONE};
use crate::float::{chance, ln};

/// The most contexts a question may have.
const VOTES: usize = 10;
const CELL_BITS: u32 = 22;
const CELLS: usize = 1 << CELL_BITS;
const WEIGHTS: usize = 1 << 14;
/// How fast the weights learn.
const RATE: f32 = 0.007;

/// How often the answer was yes in one context.
#[derive(Clone, Copy)]
struct Cell {
    yes: u16,
    seen: u8,
    /// Part of the hash, to notice when two contexts share a cell.
    tag: u8,
}

const EMPTY: Cell = Cell { yes: 32768, seen: 0, tag: 0 };

/// The memories and their weights.
pub struct Mix {
    cells: Vec<Cell>,
    weights: Vec<[f32; VOTES]>,
}

impl Mix {
    pub fn new() -> Self {
        Self { cells: vec![EMPTY; CELLS], weights: vec![[0.25; VOTES]; WEIGHTS] }
    }

    /// Codes one answer. `field` says which value is being coded (below 64), `node` which question about it.
    pub fn bit(&mut self, coder: &mut impl Coder, field: u32, node: u32, contexts: &[u32], wanted: bool) -> bool {
        let weights = &mut self.weights[((field << 8) ^ node.min(255)) as usize % WEIGHTS];
        let mut votes = [0.0; VOTES];
        let mut places = [0; VOTES];
        let mut score = 0.0;
        for (i, &context) in contexts.iter().enumerate() {
            let key = u64::from(context) ^ u64::from(field) << 32 ^ u64::from(node) << 40 ^ (i as u64) << 60;
            let hash = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let hash = (hash ^ hash >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let tag = (hash >> 20) as u8;
            places[i] = (hash >> (64 - CELL_BITS)) as usize;
            let cell = &mut self.cells[places[i]];
            if cell.tag != tag {
                *cell = Cell { tag, ..EMPTY };
            }
            if cell.seen > 0 {
                let yes = (f32::from(cell.yes) + 0.5) / 65536.0;
                votes[i] = ln(yes / (1.0 - yes)) * (1.0 - 0.5 / f32::from(cell.seen));
            }
            score += votes[i] * weights[i];
        }
        let guess = chance(score.clamp(-10.5, 10.5));
        let yes = coder.bit(((guess * ONE as f32) as u32).clamp(2, ONE - 2), wanted);

        let error = (if yes { 1.0 } else { 0.0 } - guess) * RATE;
        for i in 0..contexts.len() {
            weights[i] += error * votes[i];
            let cell = &mut self.cells[places[i]];
            let goal = if yes { 65535.0 } else { 0.0 };
            let old = f32::from(cell.yes);
            cell.yes = (old + (goal - old) / (f32::from(cell.seen) + 1.6)).clamp(16.0, 65519.0) as u16;
            cell.seen = (cell.seen + 1).min(220);
        }
        yes
    }

    /// Codes a number from zero up: how many bits it has, then the bits.
    pub fn number(&mut self, coder: &mut impl Coder, field: u32, contexts: &[u32], wanted: u32) -> u32 {
        let value = wanted.wrapping_add(1).max(1);
        let wanted_bits = value.ilog2();
        let mut bits = 0;
        while bits < 31 && self.bit(coder, field, bits, contexts, bits < wanted_bits) {
            bits += 1;
        }
        let mut result = 1;
        for i in (0..bits).rev() {
            // The top five bits are learned one by one, the rest only by their place.
            let node = if bits - i <= 5 { 32 + (bits << 6 | result) } else { 4096 + (bits << 6 | i) };
            result = result << 1 | u32::from(self.bit(coder, field, node, contexts, value >> i & 1 == 1));
        }
        result - 1
    }

    /// Codes a whole number of either sign.
    pub fn signed(&mut self, coder: &mut impl Coder, field: u32, contexts: &[u32], wanted: i32) -> i32 {
        let size = self.number(coder, field, contexts, wanted.unsigned_abs());
        if size == 0 {
            0
        } else if self.bit(coder, field, 8192 + size.min(3), contexts, wanted < 0) {
            (size as i32).wrapping_neg()
        } else {
            size as i32
        }
    }

    /// Codes a number below `1 << bits`, each bit knowing the ones before.
    pub fn choice(&mut self, coder: &mut impl Coder, field: u32, bits: u32, contexts: &[u32], wanted: u32) -> u32 {
        let mut result = 1;
        for i in (0..bits).rev() {
            result = result << 1 | u32::from(self.bit(coder, field, result, contexts, wanted >> i & 1 == 1));
        }
        result - (1 << bits)
    }

    /// Codes bytes without zeros, spelled one by one. Stops after `limit`.
    pub fn text(&mut self, coder: &mut impl Coder, field: u32, wanted: &[u8], limit: usize) -> Vec<u8> {
        let mut text: Vec<u8> = Vec::new();
        while text.len() <= limit {
            let n = text.len();
            let back = |k: usize| if n >= k { u32::from(text[n - k]) } else { 1 };
            let digit = |c: u32| u32::from((48..58).contains(&c));
            let (a, b, c, d) = (back(1), back(2), back(3), back(4));
            let contexts = [
                0,
                a,
                a | b << 8,
                a | b << 8 | c << 16,
                a | b << 8 | c << 16 | d << 24,
                (n as u32).min(20) | 1 << 20,
                digit(a) | digit(b) << 1 | (n as u32).min(12) << 2,
            ];
            let byte = self.choice(coder, field, 8, &contexts, u32::from(wanted.get(n).copied().unwrap_or(0)));
            if byte == 0 {
                break;
            }
            text.push(byte as u8);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coder::{Decoder, Encoder};

    #[test]
    fn values_come_back() {
        let numbers = [0, 1, 2, 3, 7, 8, 100, 65_535, 1 << 20, u32::MAX - 1];
        let signed = [0, 1, -1, 5, -300, i32::MAX, -i32::MAX];
        let (mut mix, mut coder) = (Mix::new(), Encoder::new());
        for n in numbers {
            mix.number(&mut coder, 1, &[0, n], n);
        }
        for n in signed {
            mix.signed(&mut coder, 2, &[0], n);
        }
        mix.choice(&mut coder, 3, 12, &[0], 2741);
        mix.text(&mut coder, 4, "Capablanca, José".as_bytes(), 100);
        let bytes = coder.finish();
        let (mut mix, mut coder) = (Mix::new(), Decoder::new(&bytes));
        for n in numbers {
            assert_eq!(mix.number(&mut coder, 1, &[0, n], 0), n);
        }
        for n in signed {
            assert_eq!(mix.signed(&mut coder, 2, &[0], 0), n);
        }
        assert_eq!(mix.choice(&mut coder, 3, 12, &[0], 0), 2741);
        assert_eq!(mix.text(&mut coder, 4, b"", 100), "Capablanca, José".as_bytes());
    }
}
