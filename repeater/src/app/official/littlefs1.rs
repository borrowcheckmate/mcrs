//! Reads the LittleFS version 1 that the official firmware uses on nRF boards.
//! Ours is version 2, which can't.
use crate::platform::storage::Error;
use alloc::{vec, vec::Vec};

const BLOCK_LEN: usize = 128;
/// The revision, the length and the next pair of blocks.
const HEADER_LEN: usize = 16;
const CRC_LEN: usize = 4;
/// In the length: the directory goes on in the next pair of blocks.
const CONTINUES: u32 = 0x8000_0000;
const FILE: u8 = 0x11;
const SUPERBLOCK: u8 = 0x2e;
/// Set on an entry while it is being moved.
const MOVING: u8 = 0x80;

/// Reads a file in the top directory of `disk`.
pub fn read(disk: &[u8], name: &str) -> Result<Vec<u8>, Error> {
    let superblock = newest(disk, [0, 1]).ok_or(Error::Corrupt)?;
    let mut pair = top_directory(superblock).ok_or(Error::Corrupt)?;
    // A damaged disk could send us round in circles.
    for _ in 0..disk.len() / BLOCK_LEN {
        let block = newest(disk, pair).ok_or(Error::Corrupt)?;
        let mut entries = &block[HEADER_LEN..];
        while let [kind, extra, attributes, name_len, ..] = *entries {
            let name_at = 4 + extra as usize + attributes as usize;
            let end = name_at + name_len as usize;
            let entry = entries.get(..end).ok_or(Error::Corrupt)?;
            if kind & !MOVING == FILE && entry[name_at..] == *name.as_bytes() {
                return contents(disk, entry).ok_or(Error::Corrupt);
            }
            entries = &entries[end..];
        }
        if word(block, 4).is_none_or(|len| len & CONTINUES == 0) {
            return Err(Error::NotFound);
        }
        pair = words(block, 8).ok_or(Error::Corrupt)?;
    }
    Err(Error::Corrupt)
}

fn top_directory(superblock: &[u8]) -> Option<[u32; 2]> {
    let entry = superblock.get(HEADER_LEN..)?;
    let known = entry.first() == Some(&SUPERBLOCK)
        && word(entry, 12)? as usize == BLOCK_LEN
        && entry.get(24..32)? == b"littlefs";
    known.then(|| words(entry, 4))?
}

/// Directories are written to two blocks in turn, so that one is always whole.
fn newest(disk: &[u8], pair: [u32; 2]) -> Option<&[u8]> {
    let [first, second] = pair.map(|index| {
        let block = block(disk, index)?;
        let len = (word(block, 4)? & !CONTINUES) as usize;
        let whole = block.get(..len)?;
        (len >= HEADER_LEN + CRC_LEN && crc(whole) == 0).then(|| &whole[..len - CRC_LEN])
    });
    let (Some(a), Some(b)) = (first, second) else {
        return first.or(second);
    };
    // The revision can wrap.
    let is_newer = word(b, 0)?.wrapping_sub(word(a, 0)?) as i32 >= 0;
    Some(if is_newer { b } else { a })
}

/// A file is a list of blocks that is read from the end. Each block but the
/// first starts with pointers, and the first pointer is to the block before it.
fn contents(disk: &[u8], entry: &[u8]) -> Option<Vec<u8>> {
    let mut index = word(entry, 4)?;
    let len = word(entry, 8)? as usize;
    if len > disk.len() {
        return None;
    }
    let data_at = |number: u32| match number {
        0 => 0,
        _ => 4 * (number.trailing_zeros() as usize + 1),
    };
    let (mut number, mut part) = (0, len);
    while part > BLOCK_LEN - data_at(number) {
        part -= BLOCK_LEN - data_at(number);
        number += 1;
    }
    let mut file = vec![0; len];
    let mut end = len;
    while end > 0 {
        let block = block(disk, index)?;
        let start = data_at(number);
        file[end - part..end].copy_from_slice(&block[start..start + part]);
        end -= part;
        if end > 0 {
            index = word(block, 0)?;
            number -= 1;
            part = BLOCK_LEN - data_at(number);
        }
    }
    Some(file)
}

fn block(disk: &[u8], index: u32) -> Option<&[u8]> {
    disk.as_chunks::<BLOCK_LEN>()
        .0
        .get(index as usize)
        .map(|block| &block[..])
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*bytes))
}

fn words(bytes: &[u8], at: usize) -> Option<[u32; 2]> {
    Some([word(bytes, at)?, word(bytes, at + 4)?])
}

/// The usual CRC-32 without its last step, so it is zero over data followed by
/// its own CRC.
pub(super) fn crc(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1))
        })
    })
}
