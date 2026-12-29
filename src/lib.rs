//! Packs the game files that Lichess publishes into about a quarter of their size, and gives back exactly the same text.
//!
//! ```
//! # fn main() -> Result<(), zugzip::Error> {
//! let text = b"[Event \"Any text works, Lichess games get small\"]\n";
//! let packed = zugzip::pack(text);
//! assert_eq!(zugzip::unpack(&packed)?, text);
//! # Ok(())
//! # }
//! ```
//!
//! [`pack_stream`] and [`unpack_stream`] work on files of any size.

mod block;
mod book;
#[doc(hidden)]
pub mod cli;
mod coder;
mod file;
mod float;
mod game;
mod mix;
mod model;
mod moves;
mod notation;
mod zst;

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};

/// How to pack or unpack.
#[derive(Clone, Debug)]
pub struct Options {
    /// Blocks packed or unpacked at the same time; zero means one for each processor.
    pub threads: usize,
    /// Bytes of text in each block, at most 1 GB. Larger blocks pack better, and take more memory. Only for packing.
    pub block_size: usize,
    /// Unpack each block after packing it and compare. Only for packing.
    pub check: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { threads: 0, block_size: 64 << 20, check: true }
    }
}

impl Options {
    fn threads(&self) -> usize {
        match self.threads {
            0 => std::thread::available_parallelism().map_or(1, Into::into),
            n => n,
        }
    }
}

/// What was packed or unpacked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Size of the text.
    pub text_bytes: u64,
    /// Size of the packed file.
    pub packed_bytes: u64,
    /// Games packed as games. Zero when unpacking.
    pub games: u64,
    /// Games or other pieces kept as plain text, which take more space. Zero when unpacking.
    pub odd: u64,
}

/// Why a file could not be packed or unpacked.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing failed.
    Io(io::Error),
    /// The file was not made by zugzip.
    NotZugzip,
    /// The file was made by a newer zugzip.
    Version(u8),
    /// The file is cut short or was changed.
    Damaged,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::NotZugzip => f.write_str("not a zugzip file"),
            Self::Version(version) => write!(f, "made by a newer zugzip (format {version})"),
            Self::Damaged => f.write_str("the file is damaged or incomplete"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Io(error) = self { Some(error) } else { None }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Packs text held in memory with the default [`Options`].
pub fn pack(text: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    file::pack_stream(text, &mut packed, &Options::default(), |_| {}).expect("memory can be read and written");
    packed
}

/// Unpacks a file held in memory.
///
/// # Errors
///
/// If `packed` is not a whole zugzip file.
pub fn unpack(packed: &[u8]) -> Result<Vec<u8>, Error> {
    let mut text = Vec::new();
    file::unpack_stream(packed, &mut text, &Options::default(), |_| {})?;
    Ok(text)
}

/// Packs a file of any size. If `input` is compressed with zstd, as Lichess publishes it, packs the text inside.
///
/// `progress` is called after each block with the numbers so far.
///
/// # Errors
///
/// If reading or writing fails.
pub fn pack_stream(
    input: impl Read + Send,
    output: &mut impl Write,
    options: &Options,
    progress: impl FnMut(&Stats),
) -> Result<Stats, Error> {
    let mut input = BufReader::with_capacity(1 << 20, input);
    if zst::is_zst(input.fill_buf()?) {
        file::pack_stream(zst::Zst::new(input), output, options, progress)
    } else {
        file::pack_stream(input, output, options, progress)
    }
}

/// Unpacks a file of any size. What was written before an error is right as far as it goes.
///
/// `progress` is called after each block with the numbers so far.
///
/// # Errors
///
/// If reading or writing fails, or `input` is not a whole zugzip file.
pub fn unpack_stream(
    input: impl Read + Send,
    output: &mut impl Write,
    options: &Options,
    progress: impl FnMut(&Stats),
) -> Result<Stats, Error> {
    file::unpack_stream(BufReader::with_capacity(1 << 20, input), output, options, progress)
}
