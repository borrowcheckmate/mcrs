//! Settings that are filled into a finished image, so that an owner's settings
//! don't need a build of their own.
//!
//! The image holds one block of 4124 bytes. All numbers are little-endian:
//!
//! | Offset | Bytes | Contents |
//! | --- | --- | --- |
//! | 0 | 16 | Marker: `4d 43 52 53 f1 53 45 54 54 49 4e 47 53 8b 2e d4`, once in the image |
//! | 16 | 4 | Format version: 1 |
//! | 20 | 4 | Length of the text in bytes, 0 to 4096 |
//! | 24 | 4 | CRC-32 of those bytes of text, as zlib's `crc32`: 0 for no text |
//! | 28 | 4096 | The text. Bytes past its length are ignored; an empty block has zeros |
//!
//! The text is UTF-8 with the keys of `profiles/`: a `key=value` line per
//! setting, empty lines and lines that start with `#`. In a value, `\\`, `\n`
//! and `\r` stand for a backslash, newline and carriage return. A key that is
//! unknown, a private key (`identity.seed`, `identity.expanded`), a wrong value
//! or settings too long to save make the repeater ignore the whole block. MQTT
//! keys are unknown to builds without MQTT.
//!
//! The text wins from the built-in settings and from those taken over from the
//! official firmware, but not from settings this firmware has saved. If it
//! names a region, it brings all regions of a new repeater, as a profile does.

use super::official::littlefs1::crc;
use alloc::vec::Vec;
use core::ptr;

/// The most bytes of text a block holds, as much as saved settings can have.
pub const TEXT_CAPACITY: usize = 4096;
const HEADER_LEN: usize = 28;
const MARKER_LEN: usize = 16;
const VERSION: u32 = 1;

// Only used to build the block, so that the image holds it once.
const fn empty() -> [u8; HEADER_LEN + TEXT_CAPACITY] {
    let marker: [u8; MARKER_LEN] = *b"MCRS\xf1SETTINGS\x8b\x2e\xd4";
    let mut block = [0; HEADER_LEN + TEXT_CAPACITY];
    let mut index = 0;
    while index < MARKER_LEN {
        block[index] = marker[index];
        index += 1;
    }
    block[MARKER_LEN] = VERSION as u8;
    block
}

#[used]
static BLOCK: [u8; HEADER_LEN + TEXT_CAPACITY] = empty();

/// The block of this image.
pub fn image() -> Vec<u8> {
    image_bytes().collect()
}

fn image_bytes() -> impl Iterator<Item = u8> {
    let block = (&raw const BLOCK).cast::<u8>();
    // SAFETY: every offset is inside `BLOCK`. A tool changes the bytes after the
    // build, so the compiler must not assume what they are.
    (0..HEADER_LEN + TEXT_CAPACITY).map(move |at| unsafe { ptr::read_volatile(block.add(at)) })
}

/// This image's block with `text` in it, as a tool fills it. `None` if the text
/// is too long.
pub fn filled(text: &[u8]) -> Option<Vec<u8>> {
    let mut block = image();
    block
        .get_mut(HEADER_LEN..HEADER_LEN + text.len())?
        .copy_from_slice(text);
    block[20..24].copy_from_slice(&(text.len() as u32).to_le_bytes());
    block[24..28].copy_from_slice(&(!crc(text)).to_le_bytes());
    Some(block)
}

/// The text of `block`, empty if nothing was filled in, or what is wrong.
pub(super) fn text(block: &[u8]) -> Result<&str, &'static str> {
    let word = |at: usize| {
        block
            .get(at..at + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let marker = block.get(..MARKER_LEN);
    if !marker.is_some_and(|marker| marker.iter().copied().eq(image_bytes().take(MARKER_LEN))) {
        return Err("wrong marker");
    }
    if word(16) != Some(VERSION) {
        return Err("unknown format version");
    }
    let text = word(20)
        .map(|len| len as usize)
        .filter(|len| *len <= TEXT_CAPACITY)
        .and_then(|len| block.get(HEADER_LEN..HEADER_LEN + len))
        .ok_or("wrong length")?;
    if word(24) != Some(!crc(text)) {
        return Err("wrong checksum");
    }
    core::str::from_utf8(text).map_err(|_| "not UTF-8")
}

/// Whether `block` names regions, so that a new repeater gets none besides them.
pub(super) fn brings_regions(block: &[u8]) -> bool {
    text(block).is_ok_and(|text| {
        text.lines()
            .filter_map(|line| line.trim().strip_prefix("region.")?.split_once('='))
            .any(|(name, _)| !matches!(name.trim(), "default" | "capture"))
    })
}

/// Says on the console why the block is not used.
pub(super) fn report(reason: &str) {
    defmt::warn!("settings in the image ignored: {}", reason);
    crate::platform::log_fmt(format_args!("settings in the image ignored: {reason}"));
}

#[cfg(test)]
mod tests;
