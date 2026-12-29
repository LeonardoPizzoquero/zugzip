//! Reads `.zst` files the way Lichess publishes them: many frames one after the other, with small frames of notes for
//! parallel readers in between.

use std::io::{self, BufRead, Chain, Cursor, Read};

use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

const FRAME: u32 = 0xFD2F_B528;
/// Notes that a reader must skip have one of sixteen numbers from here.
const NOTE: u32 = 0x184D_2A50;

type Start<R> = Chain<Cursor<[u8; 4]>, R>;

/// Whether a file with these first bytes is compressed with zstd.
pub fn is_zst(start: &[u8]) -> bool {
    start.first_chunk().is_some_and(|&bytes| {
        let magic = u32::from_le_bytes(bytes);
        magic == FRAME || magic & !15 == NOTE
    })
}

/// Reads the text inside a `.zst` file.
pub struct Zst<R: BufRead> {
    /// Between frames.
    file: Option<R>,
    /// Inside a frame.
    frame: Option<StreamingDecoder<Start<R>, FrameDecoder>>,
}

impl<R: BufRead> Zst<R> {
    pub fn new(file: R) -> Self {
        Self { file: Some(file), frame: None }
    }

    /// Opens the next frame, if there is one.
    fn advance(&mut self) -> io::Result<bool> {
        let Some(mut file) = self.file.take() else { return Ok(false) };
        loop {
            if file.fill_buf()?.is_empty() {
                return Ok(false);
            }
            let mut magic = [0; 4];
            file.read_exact(&mut magic)?;
            if u32::from_le_bytes(magic) & !15 != NOTE {
                let decoder = StreamingDecoder::new(Cursor::new(magic).chain(file)).map_err(io::Error::other)?;
                self.frame = Some(decoder);
                return Ok(true);
            }
            let mut length = [0; 4];
            file.read_exact(&mut length)?;
            let length = u64::from(u32::from_le_bytes(length));
            if io::copy(&mut file.by_ref().take(length), &mut io::sink())? < length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

impl<R: BufRead> Read for Zst<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(frame) = &mut self.frame {
                let n = frame.read(out)?;
                if n > 0 {
                    return Ok(n);
                }
                self.file = self.frame.take().map(|frame| frame.into_inner().into_inner().1);
            }
            if !self.advance()? {
                return Ok(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    #[test]
    fn frames_and_notes() {
        let note = [0x50, 0x2A, 0x4D, 0x18, 3, 0, 0, 0, 9, 9, 9];
        let frame = |text: &str| compress_to_vec(text.as_bytes(), CompressionLevel::Fastest);
        let file = [&note[..], &frame("one "), &note, &frame("two "), &frame("three")].concat();
        assert!(is_zst(&file) && is_zst(&frame("x")) && !is_zst(b"[Event") && !is_zst(b""));
        let mut text = String::new();
        Zst::new(&file[..]).read_to_string(&mut text).unwrap();
        assert_eq!(text, "one two three");
        for cut in [2, 6, 9, 15, file.len() - 3] {
            assert!(Zst::new(&file[..cut]).read_to_end(&mut Vec::new()).is_err(), "{cut}");
        }
    }
}
