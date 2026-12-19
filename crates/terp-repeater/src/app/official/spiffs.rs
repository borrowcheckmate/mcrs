//! Reads the SPIFFS that the official firmware uses on ESP32 boards, as
//! ESP-IDF 4.4 sets it up: blocks of one sector and pages of 256 bytes.
//!
//! The first page of a block lists the object of each other page. A file has an
//! index page with its name, size and the page numbers of its contents.
use crate::platform::storage::Error;
use alloc::vec::Vec;
use embedded_storage::nor_flash::NorFlash;

const BLOCK_LEN: u32 = 4096;
const PAGE_LEN: usize = 256;
const PAGES_PER_BLOCK: u32 = BLOCK_LEN / PAGE_LEN as u32;
/// The object, the number of the page within it, and flags.
const HEADER_LEN: usize = 5;
const DATA_LEN: usize = PAGE_LEN - HEADER_LEN;
/// In an index page.
const SIZE_AT: usize = 8;
const NAME_AT: usize = 13;
const NAME_LEN: usize = 32;
const TABLE_AT: usize = 49;
/// The object is an index, not contents.
const INDEX_ID: u16 = 0x8000;
// The flags are set when 0, except `DELETED` and `DELETING`.
const USED: u8 = 0x01;
const FINAL: u8 = 0x02;
const INDEX: u8 = 0x04;
const DELETING: u8 = 0x40;
const DELETED: u8 = 0x80;

/// Reads a file from the `len` bytes of flash at `start`.
///
/// Returns as much of it as there is, as the official firmware does with a file
/// that was being replaced when the power failed.
// shortcut: only the first index page, so up to 25 KB. No file we read comes
// near that.
pub fn read(flash: &mut impl NorFlash, start: u32, len: u32, name: &str) -> Result<Vec<u8>, Error> {
    let mut disk = Disk {
        flash,
        start,
        blocks: len / BLOCK_LEN,
    };
    // A power cut can leave two index pages for a file.
    let mut found: Option<Vec<u8>> = None;
    disk.each_page(|disk, id, number| {
        let mut index = [0; PAGE_LEN];
        if id & INDEX_ID != 0 {
            disk.read(number, &mut index[..TABLE_AT])?;
            if word(&index, 2) == 0
                && index[4] & (DELETED | DELETING | FINAL) == DELETED | DELETING
                && is_named(&index[NAME_AT..NAME_AT + NAME_LEN], name)
            {
                disk.read(number, &mut index)?;
                let file = disk.contents(id & !INDEX_ID, &index)?;
                if found.as_ref().is_none_or(|old| file.len() > old.len()) {
                    found = Some(file);
                }
            }
        }
        Ok(None::<()>)
    })?;
    found.ok_or(Error::NotFound)
}

struct Disk<'a, F> {
    flash: &'a mut F,
    start: u32,
    blocks: u32,
}

impl<F: NorFlash> Disk<'_, F> {
    fn read(&mut self, number: u32, buffer: &mut [u8]) -> Result<(), Error> {
        let at = self.start + number * PAGE_LEN as u32;
        self.flash.read(at, buffer).map_err(|_| Error::Io)
    }

    /// Calls `visit` with the object and number of each page in use, until it
    /// returns something.
    fn each_page<T>(
        &mut self,
        mut visit: impl FnMut(&mut Self, u16, u32) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
        for block in 0..self.blocks {
            let first = block * PAGES_PER_BLOCK;
            let mut lookup = [0; PAGE_LEN];
            self.read(first, &mut lookup)?;
            // Also tells whether this is SPIFFS at all, and of this size.
            let magic = (0x2014_0529 ^ PAGE_LEN as u32 ^ (self.blocks - block)) as u16;
            if word(&lookup, PAGE_LEN - 4) != magic {
                continue;
            }
            for page in 1..PAGES_PER_BLOCK {
                let id = word(&lookup, 2 * (page as usize - 1));
                // Deleted and free pages.
                if id != 0
                    && id != u16::MAX
                    && let Some(found) = visit(self, id, first + page)?
                {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    /// The contents of the object, up to the first page that is missing.
    fn contents(&mut self, id: u16, index: &[u8; PAGE_LEN]) -> Result<Vec<u8>, Error> {
        let size = u32::from(word(index, SIZE_AT)) | u32::from(word(index, SIZE_AT + 2)) << 16;
        // All ones until the first write.
        let size = if size == u32::MAX { 0 } else { size as usize };
        let mut file = Vec::new();
        for (span, entry) in index[TABLE_AT..].as_chunks::<2>().0.iter().enumerate() {
            let part = (size - file.len()).min(DATA_LEN);
            if part == 0 {
                break;
            }
            let number = u32::from(u16::from_le_bytes(*entry));
            let page = match self.data(number, id, span)? {
                Some(page) => page,
                // A power cut while it tidied up can leave the index behind,
                // with the page elsewhere.
                None => match self.each_page(|disk, found, number| {
                    if found == id {
                        disk.data(number, id, span)
                    } else {
                        Ok(None)
                    }
                })? {
                    Some(page) => page,
                    None => break,
                },
            };
            file.extend_from_slice(&page[HEADER_LEN..HEADER_LEN + part]);
        }
        Ok(file)
    }

    /// The page, if it is part `span` of the contents of the object.
    fn data(&mut self, number: u32, id: u16, span: usize) -> Result<Option<[u8; PAGE_LEN]>, Error> {
        if number >= self.blocks * PAGES_PER_BLOCK || number.is_multiple_of(PAGES_PER_BLOCK) {
            return Ok(None);
        }
        let mut page = [0; PAGE_LEN];
        self.read(number, &mut page)?;
        let whole = word(&page, 0) == id
            && usize::from(word(&page, 2)) == span
            && page[4] & (USED | FINAL | INDEX | DELETED) == INDEX | DELETED;
        Ok(whole.then_some(page))
    }
}

fn is_named(field: &[u8], name: &str) -> bool {
    field.split(|byte| *byte == 0).next() == Some(name.as_bytes())
}

/// The two bytes at `at`, which the caller keeps in bounds.
fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
