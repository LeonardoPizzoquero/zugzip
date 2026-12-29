//! Range coder: turns choices with known chances into bytes, and back.
//!
//! The same model code runs to write and to read. It asks a [`Coder`] to code each choice: the encoder writes the wanted
//! one, the decoder ignores what is wanted and answers with the one in the file.

/// Chances of a yes/no question are out of this number.
pub const ONE: u32 = 65536;

/// Codes one choice at a time.
pub trait Coder {
    /// Codes a choice among `chances.len()`, whose sum is `total`. Every chance must be above zero.
    fn pick(&mut self, chances: &[u32], total: u32, wanted: usize) -> usize;

    /// Codes a yes/no question; `yes` is the chance of yes out of [`ONE`].
    fn bit(&mut self, yes: u32, wanted: bool) -> bool {
        self.pick(&[ONE - yes, yes], ONE, usize::from(wanted)) == 1
    }
}

/// Writes choices.
pub struct Encoder {
    low: u64,
    range: u32,
    cache: u8,
    pending: u64,
    bytes: Vec<u8>,
}

impl Encoder {
    pub fn new() -> Self {
        Self { low: 0, range: u32::MAX, cache: 0, pending: 1, bytes: Vec::new() }
    }

    /// Moves the top byte out, holding back bytes that a carry could still change.
    fn shift(&mut self) {
        if self.low < 0xFF00_0000 || self.low > 0xFFFF_FFFF {
            let carry = (self.low >> 32) as u8;
            let mut byte = self.cache;
            while self.pending > 0 {
                self.bytes.push(byte.wrapping_add(carry));
                byte = 0xFF;
                self.pending -= 1;
            }
            self.cache = (self.low >> 24) as u8;
        }
        self.pending += 1;
        self.low = (self.low & 0x00FF_FFFF) << 8;
    }

    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift();
        }
        self.bytes
    }
}

impl Coder for Encoder {
    #[inline]
    fn pick(&mut self, chances: &[u32], total: u32, wanted: usize) -> usize {
        let before: u32 = chances[..wanted].iter().sum();
        let unit = self.range / total;
        self.low += u64::from(before) * u64::from(unit);
        self.range = unit * chances[wanted];
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
        wanted
    }
}

/// Reads choices. Past the end of the bytes it reads zeros, so it never fails; checksums tell if the result is right.
pub struct Decoder<'a> {
    code: u32,
    range: u32,
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Decoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        // The first byte written is always the empty cache.
        let mut decoder = Self { code: 0, range: u32::MAX, bytes, at: 1 };
        for _ in 0..4 {
            decoder.code = decoder.code << 8 | decoder.next();
        }
        decoder
    }

    fn next(&mut self) -> u32 {
        let byte = self.bytes.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        u32::from(byte)
    }
}

impl Coder for Decoder<'_> {
    #[inline]
    fn pick(&mut self, chances: &[u32], total: u32, _: usize) -> usize {
        let unit = self.range / total;
        let value = (self.code / unit).min(total - 1);
        let (mut choice, mut before) = (0, 0);
        while before + chances[choice] <= value {
            before += chances[choice];
            choice += 1;
        }
        self.code = self.code.wrapping_sub(before * unit);
        self.range = unit * chances[choice];
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | self.next();
        }
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back() {
        let mut seed = 7u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        let choices: Vec<(Vec<u32>, usize)> = (0..20_000)
            .map(|_| {
                let chances: Vec<u32> = (0..2 + random(30)).map(|_| 1 + random(2000)).collect();
                let wanted = random(chances.len() as u32) as usize;
                (chances, wanted)
            })
            .collect();
        let mut encoder = Encoder::new();
        for (chances, wanted) in &choices {
            encoder.pick(chances, chances.iter().sum(), *wanted);
            encoder.bit(ONE - 2, true);
        }
        let bytes = encoder.finish();
        let mut decoder = Decoder::new(&bytes);
        for (chances, wanted) in &choices {
            assert_eq!(decoder.pick(chances, chances.iter().sum(), 0), *wanted);
            assert!(decoder.bit(ONE - 2, false));
        }
    }
}
