//! The file: a short head, then blocks that stand alone, then an end mark.
//!
//! ```text
//! head   "ZUGZIP", 0, version
//! block  kind (1 packed, 2 as it is), size of the text, size of the data, CRC-32 of the text, CRC-32 of the data, data
//! end    0, size of the whole text (8 bytes)
//! ```
//!
//! Numbers are little-endian and have 4 bytes, except where said.

use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::{Error, Options, Stats, block};

const HEAD: &[u8; 7] = b"ZUGZIP\0";
const VERSION: u8 = 1;
const END: u8 = 0;
const PACKED: u8 = 1;
const PLAIN: u8 = 2;
/// The largest block that can be read, and written.
const LARGEST: usize = 1 << 30;

struct Block {
    kind: u8,
    data: Vec<u8>,
    size: usize,
    crc: u32,
    games: u64,
    odd: u64,
}

/// Packs one piece of text. With `check`, unpacks it too, and keeps it as it is if something differs.
fn pack(text: Vec<u8>, check: bool) -> Block {
    let crc = crc32fast::hash(&text);
    let size = text.len();
    let packed = std::str::from_utf8(&text).ok().filter(|text| !text.contains('\0')).map(block::pack);
    let packed = packed.filter(|packed| {
        packed.bytes.len() < size && (!check || block::unpack(&packed.bytes, size).is_some_and(|again| again == text))
    });
    match packed {
        Some(packed) => Block { kind: PACKED, data: packed.bytes, size, crc, games: packed.games, odd: packed.odd },
        None => Block { kind: PLAIN, data: text, size, crc, games: 0, odd: 1 },
    }
}

fn unpack(block: Block) -> Result<Vec<u8>, Error> {
    let text = if block.kind == PLAIN { Some(block.data) } else { block::unpack(&block.data, block.size) };
    text.filter(|text| text.len() == block.size && crc32fast::hash(text) == block.crc).ok_or(Error::Damaged)
}

/// Runs `work` on each item in several threads and gives the results to `done` in the order of the items.
///
/// `next` runs in a thread of its own and `done` in this one. Besides the items being worked on, only two wait, and at most one result for each
/// thread.
fn in_order<T: Send, U: Send>(
    threads: usize,
    mut next: impl FnMut() -> Result<Option<T>, Error> + Send,
    work: impl Fn(T) -> U + Sync,
    mut done: impl FnMut(U) -> Result<(), Error>,
) -> Result<(), Error> {
    thread::scope(|scope| {
        // Each item travels with the way back for its result; the ways back wait in line, in order.
        let (send_item, items) = sync_channel::<(T, SyncSender<U>)>(1);
        let (send_result, results) = sync_channel::<Result<Receiver<U>, Error>>(threads);
        let items = Arc::new(Mutex::new(items));
        let work = &work;
        for _ in 0..threads {
            let items = Arc::clone(&items);
            scope.spawn(move || {
                loop {
                    let item = items.lock().map(|items| items.recv());
                    let Ok(Ok((item, back))) = item else { break };
                    // The other end is gone only when the work was given up.
                    let _ = back.send(work(item));
                }
            });
        }
        scope.spawn(move || {
            loop {
                let line = match next() {
                    Ok(None) => break,
                    Ok(Some(item)) => {
                        let (back, result) = sync_channel(1);
                        if send_item.send((item, back)).is_err() {
                            break;
                        }
                        Ok(result)
                    }
                    Err(error) => Err(error),
                };
                let failed = line.is_err();
                if send_result.send(line).is_err() || failed {
                    break;
                }
            }
        });
        // The threads stop when the results are dropped, which also happens if this returns early.
        for result in results {
            done(result?.recv().map_err(|_| Error::Damaged)?)?;
        }
        Ok(())
    })
}

/// Cuts text into blocks between games.
struct Cutter<R> {
    input: R,
    rest: Vec<u8>,
    size: usize,
    ended: bool,
}

impl<R: Read> Cutter<R> {
    fn next(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if !self.ended {
            let missing = self.size.saturating_sub(self.rest.len()) as u64;
            self.ended = (self.input.by_ref().take(missing).read_to_end(&mut self.rest)? as u64) < missing;
        }
        if self.ended {
            let last = std::mem::take(&mut self.rest);
            return Ok((!last.is_empty()).then_some(last));
        }
        // Without a new game in sight, cut before the last whole letter.
        let letter = (0..4).map(|back| self.rest.len() - 1 - back).find(|&at| self.rest[at] & 0xC0 != 0x80);
        let cut = block::last_start(&self.rest).or(letter.filter(|&at| at > 0)).unwrap_or(self.rest.len());
        let rest = self.rest.split_off(cut);
        Ok(Some(std::mem::replace(&mut self.rest, rest)))
    }
}

/// Packs everything in `input`. `progress` is called after each block.
pub fn pack_stream(
    input: impl Read + Send,
    output: &mut impl Write,
    options: &Options,
    mut progress: impl FnMut(&Stats),
) -> Result<Stats, Error> {
    let size = options.block_size.clamp(16, LARGEST);
    let mut cutter = Cutter { input, rest: Vec::new(), size, ended: false };
    let mut stats = Stats { packed_bytes: 8, ..Stats::default() };
    output.write_all(HEAD)?;
    output.write_all(&[VERSION])?;
    in_order(
        options.threads(),
        || cutter.next(),
        |text| pack(text, options.check),
        |block| {
            output.write_all(&[block.kind])?;
            for number in [block.size as u32, block.data.len() as u32, block.crc, crc32fast::hash(&block.data)] {
                output.write_all(&number.to_le_bytes())?;
            }
            output.write_all(&block.data)?;
            stats.text_bytes += block.size as u64;
            stats.packed_bytes += 17 + block.data.len() as u64;
            stats.games += block.games;
            stats.odd += block.odd;
            progress(&stats);
            Ok(())
        },
    )?;
    output.write_all(&[END])?;
    output.write_all(&stats.text_bytes.to_le_bytes())?;
    output.flush()?;
    stats.packed_bytes += 9;
    Ok(stats)
}

/// Unpacks everything in `input`. `progress` is called after each block.
pub fn unpack_stream(
    mut input: impl Read + Send,
    output: &mut impl Write,
    options: &Options,
    mut progress: impl FnMut(&Stats),
) -> Result<Stats, Error> {
    let mut head = [0; 8];
    input.read_exact(&mut head).map_err(|_| Error::NotZugzip)?;
    if head[..7] != HEAD[..] {
        return Err(Error::NotZugzip);
    }
    if head[7] != VERSION {
        return Err(Error::Version(head[7]));
    }
    let mut stats = Stats { packed_bytes: 8, ..Stats::default() };
    let promised = Mutex::new(0);
    in_order(
        options.threads(),
        || {
            let block = read_block(&mut input)?;
            if let Err(total) = block {
                *promised.lock().map_err(|_| Error::Damaged)? = total;
                return Ok(None);
            }
            Ok(block.ok())
        },
        |block| {
            let packed = block.data.len();
            unpack(block).map(|text| (text, packed))
        },
        |result| {
            let (text, packed) = result?;
            output.write_all(&text)?;
            stats.text_bytes += text.len() as u64;
            stats.packed_bytes += 17 + packed as u64;
            progress(&stats);
            Ok(())
        },
    )?;
    output.flush()?;
    stats.packed_bytes += 9;
    let promised = promised.into_inner().map_err(|_| Error::Damaged)?;
    if promised == stats.text_bytes { Ok(stats) } else { Err(Error::Damaged) }
}

/// Reads the next block, or the size of the whole text at the end of the file.
fn read_block(input: &mut impl Read) -> Result<Result<Block, u64>, Error> {
    let cut_short = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof => Error::Damaged,
        _ => Error::Io(error),
    };
    let mut kind = [0];
    input.read_exact(&mut kind).map_err(cut_short)?;
    if kind[0] == END {
        let mut total = [0; 8];
        input.read_exact(&mut total).map_err(cut_short)?;
        let more = input.read(&mut [0])? > 0;
        return if more { Err(Error::Damaged) } else { Ok(Err(u64::from_le_bytes(total))) };
    }
    let mut number = || {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes).map(|()| u32::from_le_bytes(bytes)).map_err(cut_short)
    };
    let (size, length, crc, data_crc) = (number()? as usize, number()? as usize, number()?, number()?);
    if kind[0] > PLAIN || size > LARGEST || length > LARGEST {
        return Err(Error::Damaged);
    }
    let mut data = Vec::new();
    input.take(length as u64).read_to_end(&mut data)?;
    if data.len() != length || crc32fast::hash(&data) != data_crc {
        return Err(Error::Damaged);
    }
    Ok(Ok(Block { kind: kind[0], data, size, crc, games: 0, odd: 0 }))
}
