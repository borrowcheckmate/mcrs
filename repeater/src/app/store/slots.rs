//! One copy of the settings in flash: a header and then the data.
use crate::{app::official::littlefs1::crc, platform::storage::Error};
use alloc::{vec, vec::Vec};
use embedded_storage::nor_flash::NorFlash;

/// Two erase pages.
pub const SLOT_LEN: u32 = 8192;
pub(super) const MAX_LEN: usize = 4096;
const MAGIC: [u8; 4] = *b"MCSL";
/// The magic, sequence number, length and checksum.
const HEADER_LEN: usize = 16;

pub(super) struct Slot {
    pub sequence: u32,
    pub data: Vec<u8>,
}

fn header(sequence: u32, data: &[u8]) -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    header[..4].copy_from_slice(&MAGIC);
    header[4..8].copy_from_slice(&sequence.to_le_bytes());
    header[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let check = crc(&[&header[4..12], data].concat());
    header[12..].copy_from_slice(&check.to_le_bytes());
    header
}

/// The slot at `at`, unless it is empty or damaged.
pub(super) fn read(flash: &mut impl NorFlash, at: u32) -> Result<Option<Slot>, Error> {
    let mut found = [0; HEADER_LEN];
    flash.read(at, &mut found).map_err(|_| Error::Io)?;
    let word = |at| u32::from_le_bytes([found[at], found[at + 1], found[at + 2], found[at + 3]]);
    let (sequence, len) = (word(4), word(8) as usize);
    if found[..4] != MAGIC || len > MAX_LEN {
        return Ok(None);
    }
    let mut data = vec![0; len];
    flash
        .read(at + HEADER_LEN as u32, &mut data)
        .map_err(|_| Error::Io)?;
    Ok((header(sequence, &data) == found).then_some(Slot { sequence, data }))
}

/// Replaces the slot at `at`, and reads it back.
pub(super) fn write(
    flash: &mut impl NorFlash,
    at: u32,
    sequence: u32,
    data: &[u8],
) -> Result<(), Error> {
    if data.len() > MAX_LEN {
        return Err(Error::BufferTooSmall);
    }
    let mut image = header(sequence, data).to_vec();
    image.extend_from_slice(data);
    image.resize(image.len().next_multiple_of(4), 0xff);
    flash.erase(at, at + SLOT_LEN).map_err(|_| Error::Io)?;
    // The header goes last, so that a slot is only valid once it is whole.
    flash
        .write(at + HEADER_LEN as u32, &image[HEADER_LEN..])
        .and_then(|()| flash.write(at, &image[..HEADER_LEN]))
        .map_err(|_| Error::Io)?;
    let mut written = vec![0; image.len()];
    flash.read(at, &mut written).map_err(|_| Error::Io)?;
    (written == image).then_some(()).ok_or(Error::Corrupt)
}
