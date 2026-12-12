//! Keeps the identity and settings of the official firmware when ours takes
//! over the flash pages they are in, also if the power fails halfway.
use super::{OfficialFiles, littlefs1};
use crate::{
    app::config::{APP_CONFIG_KEY, AppConfig},
    platform::{Storage, storage::Error},
};
use alloc::{string::String, vec, vec::Vec};
use defmt::{error, info, warn};

/// Storage in the flash pages where the official firmware has its files.
pub trait SharedStorage: Storage {
    /// Opens our filesystem. False if there is none, or it's damaged.
    fn mount(&mut self) -> Result<bool, Error>;
    /// Erases the pages and makes our filesystem.
    fn format(&mut self) -> Result<(), Error>;
    /// All of the pages, as the official firmware left them.
    fn read_pages(&mut self) -> Result<Vec<u8>, Error>;
    /// Reads from the start of a spare area, which has room for a config file
    /// and a header, and which formatting leaves alone.
    fn read_spare(&mut self, buffer: &mut [u8]) -> Result<(), Error>;
    /// Erases the spare area, and then writes whole words to its start.
    fn write_spare(&mut self, data: &[u8]) -> Result<(), Error>;
}

const MAGIC: u32 = u32::from_le_bytes(*b"MCRS");
const HEADER_LEN: usize = 12;
const MAX_CONFIG_LEN: usize = 4096;
/// What the spare area has to hold.
pub const SPARE_LEN: usize = HEADER_LEN + MAX_CONFIG_LEN;

/// Opens the storage, and formats it if needed. The old settings go to the
/// spare area first, and only leave it once they are in our filesystem.
pub fn open(storage: &mut impl SharedStorage) -> Result<(), Error> {
    let mounted = storage.mount()?;
    if !mounted && let Some(config) = official_settings(&storage.read_pages()?) {
        storage.write_spare(&with_header(config.as_bytes()))?;
    }
    let Some(config) = kept_settings(storage)? else {
        return if mounted { Ok(()) } else { format(storage) };
    };
    // The power can have failed while writing them. littlefs2-rust loses what
    // it writes after a half-written part, so that needs a clean start as well.
    if !mounted || storage.read(APP_CONFIG_KEY, &mut []) == Err(Error::NotFound) {
        format(storage)?;
        storage.write_atomic(APP_CONFIG_KEY, &config)?;
        let mut saved = vec![0; config.len()];
        if storage.read(APP_CONFIG_KEY, &mut saved)? != config.len() || saved != config {
            return Err(Error::Corrupt);
        }
        info!("storage: took over the official firmware's settings");
    }
    storage.write_spare(&[])
}

fn format(storage: &mut impl SharedStorage) -> Result<(), Error> {
    warn!("storage: formatting");
    storage.format()?;
    if storage.mount()? {
        Ok(())
    } else {
        Err(Error::Corrupt)
    }
}

fn official_settings(pages: &[u8]) -> Option<String> {
    let read = |name: &str| match littlefs1::read(pages, name) {
        Ok(file) => file,
        Err(Error::NotFound) => Vec::new(),
        Err(_) => {
            warn!("storage: can't read {} of the official firmware", name);
            Vec::new()
        }
    };
    let identity = littlefs1::read(pages, "_main.id").ok()?;
    let files = OfficialFiles {
        identity: &identity,
        prefs: &read("prefs.json"),
        old_prefs: &read("com_prefs"),
        regions: &read("regions2"),
        contacts: &read("s_contacts"),
    };
    let Some((config, lost)) = AppConfig::import_official(&files) else {
        error!("storage: the official firmware's private key is damaged");
        return None;
    };
    for setting in &lost {
        warn!("storage: not taken over: {}", setting.as_str());
    }
    Some(config.export_config(false))
}

fn with_header(config: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(HEADER_LEN + config.len());
    for word in [MAGIC, config.len() as u32, littlefs1::crc(config)] {
        data.extend_from_slice(&word.to_le_bytes());
    }
    data.extend_from_slice(config);
    data.resize(data.len().next_multiple_of(4), 0xff);
    data
}

fn kept_settings(storage: &mut impl SharedStorage) -> Result<Option<Vec<u8>>, Error> {
    let mut header = [0; HEADER_LEN];
    storage.read_spare(&mut header)?;
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if header[..4] != MAGIC.to_le_bytes() || len > MAX_CONFIG_LEN {
        return Ok(None);
    }
    let mut data = vec![0; HEADER_LEN + len];
    storage.read_spare(&mut data)?;
    let config = data.split_off(HEADER_LEN);
    Ok((with_header(&config)[..HEADER_LEN] == header).then_some(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use littlefs_rust::{
        BlockDevice, Config, Error as FsError, Filesystem, FilesystemOptions, Result as FsResult,
    };
    use std::{cell::RefCell, rc::Rc};
    extern crate std;

    const PAGE: usize = 4096;
    const PAGES: usize = 7;
    /// Written by the official code, see `its_nrf_files_are_found`.
    const IMAGE: &[u8] = include_bytes!("../../../tests/official-nrf.img");

    struct Flash {
        bytes: Vec<u8>,
        /// The power fails halfway through the write or erase after these.
        changes_left: usize,
    }

    /// The official pages, followed by the spare area.
    #[derive(Clone)]
    struct Board(Rc<RefCell<Flash>>);

    impl Board {
        fn new(pages: &[u8]) -> Self {
            let mut bytes = vec![0xff; (PAGES + 2) * PAGE];
            bytes[..pages.len()].copy_from_slice(pages);
            Self(Rc::new(RefCell::new(Flash {
                bytes,
                changes_left: usize::MAX,
            })))
        }

        fn change(&self, at: usize, len: usize, value: impl Fn(usize, u8) -> u8) -> FsResult<()> {
            let mut flash = self.0.borrow_mut();
            let Some(left) = flash.changes_left.checked_sub(1) else {
                return Err(FsError::Io);
            };
            flash.changes_left = left;
            let done = if left == 0 { len / 2 } else { len };
            for index in 0..done {
                let byte = &mut flash.bytes[at + index];
                *byte = value(index, *byte);
            }
            if left == 0 { Err(FsError::Io) } else { Ok(()) }
        }

        fn files(&self) -> Result<Filesystem<'_>, FsError> {
            Filesystem::mount_device_with_options(self, options())
        }
    }

    impl BlockDevice for Board {
        fn config(&self) -> Config {
            Config {
                block_size: PAGE,
                block_count: PAGES,
            }
        }
        fn read(&self, block: u32, offset: usize, out: &mut [u8]) -> FsResult<()> {
            let at = block as usize * PAGE + offset;
            out.copy_from_slice(&self.0.borrow().bytes[at..at + out.len()]);
            Ok(())
        }
        fn prog(&mut self, block: u32, offset: usize, data: &[u8]) -> FsResult<()> {
            let at = block as usize * PAGE + offset;
            self.change(at, data.len(), |index, old| old & data[index])
        }
        fn erase(&mut self, block: u32) -> FsResult<()> {
            self.change(block as usize * PAGE, PAGE, |_, _| 0xff)
        }
    }

    /// As on the boards.
    fn options() -> FilesystemOptions {
        FilesystemOptions {
            read_size: 1,
            prog_size: 4,
            cache_size: 256,
            lookahead_size: 8,
            block_cycles: Some(500),
            ..FilesystemOptions::default()
        }
    }

    fn map(error: FsError) -> Error {
        match error {
            FsError::NotFound => Error::NotFound,
            FsError::Corrupt => Error::Corrupt,
            _ => Error::Io,
        }
    }

    impl Storage for Board {
        fn read(&mut self, key: &str, buffer: &mut [u8]) -> Result<usize, Error> {
            let files = self.files().map_err(map)?;
            let len = files.stat(key).map_err(map)?.size as usize;
            if len > buffer.len() {
                return Err(Error::BufferTooSmall);
            }
            files.read_file_into(key, buffer).map_err(map)
        }
        fn write_atomic(&mut self, key: &str, data: &[u8]) -> Result<(), Error> {
            let mut files =
                Filesystem::mount_device_mut_with_options(self.clone(), options()).map_err(map)?;
            match files.remove_file(".pending") {
                Ok(()) | Err(FsError::NotFound) => {}
                Err(error) => return Err(map(error)),
            }
            files.write_file(".pending", data).map_err(map)?;
            files.sync().map_err(map)?;
            files.rename_file(".pending", key).map_err(map)?;
            files.sync().map_err(map)
        }
    }

    impl SharedStorage for Board {
        fn mount(&mut self) -> Result<bool, Error> {
            match self.files() {
                Ok(_) => Ok(true),
                Err(FsError::Corrupt) => Ok(false),
                Err(error) => Err(map(error)),
            }
        }
        fn format(&mut self) -> Result<(), Error> {
            Filesystem::format_device_with_options(self, options()).map_err(map)
        }
        fn read_pages(&mut self) -> Result<Vec<u8>, Error> {
            Ok(self.0.borrow().bytes[..PAGES * PAGE].to_vec())
        }
        fn read_spare(&mut self, buffer: &mut [u8]) -> Result<(), Error> {
            buffer.copy_from_slice(&self.0.borrow().bytes[PAGES * PAGE..][..buffer.len()]);
            Ok(())
        }
        fn write_spare(&mut self, data: &[u8]) -> Result<(), Error> {
            assert!(data.len().is_multiple_of(4));
            for page in [PAGES, PAGES + 1] {
                self.change(page * PAGE, PAGE, |_, _| 0xff).map_err(map)?;
            }
            if data.is_empty() {
                return Ok(());
            }
            self.change(PAGES * PAGE, data.len(), |index, old| old & data[index])
                .map_err(map)
        }
    }

    fn config(board: &mut Board) -> Option<String> {
        let mut buffer = [0; MAX_CONFIG_LEN];
        let len = board.read(APP_CONFIG_KEY, &mut buffer).ok()?;
        Some(String::from_utf8(buffer[..len].to_vec()).unwrap())
    }

    #[test]
    fn settings_survive_a_power_cut_at_any_moment() {
        let mut board = Board::new(IMAGE);
        open(&mut board).unwrap();
        let expected = config(&mut board).unwrap();
        for line in ["node.name=Dak", "region.default=nl-3", "region.nl-19=true"] {
            assert!(expected.lines().any(|found| found == line), "{expected}");
        }
        // Those of a new repeater are not added.
        assert!(!expected.contains("region.bx="), "{expected}");
        // The private key is not left behind in the spare area.
        let erased = |board: &Board| {
            let flash = board.0.borrow();
            flash.bytes[PAGES * PAGE..].iter().all(|byte| *byte == 0xff)
        };
        assert!(erased(&board));

        // Twice: during the first start, and again during the second.
        for first in 1.. {
            let after_first = Board::new(IMAGE);
            after_first.0.borrow_mut().changes_left = first;
            if open(&mut after_first.clone()).is_ok() {
                assert!(first > 10, "only {first} changes");
                break;
            }
            for second in 1.. {
                let mut board = Board::new(&after_first.0.borrow().bytes);
                board.0.borrow_mut().changes_left = second;
                let done = open(&mut board).is_ok();
                board.0.borrow_mut().changes_left = usize::MAX;
                open(&mut board).unwrap();
                assert!(
                    config(&mut board).as_ref() == Some(&expected) && erased(&board),
                    "{first}, {second}"
                );
                if done {
                    break;
                }
            }
        }
    }

    #[test]
    fn saved_settings_are_not_replaced() {
        let mut board = Board::new(&[]);
        open(&mut board).unwrap();
        assert!(config(&mut board).is_none());
        board
            .write_atomic(APP_CONFIG_KEY, b"node.name=New")
            .unwrap();
        board.write_spare(&with_header(b"node.name=Old")).unwrap();
        open(&mut board).unwrap();
        assert_eq!(config(&mut board).unwrap(), "node.name=New");
    }

    #[test]
    fn a_damaged_disk_does_not_panic() {
        for at in 0..IMAGE.len() {
            let mut image = IMAGE.to_vec();
            for value in [0, 0xff, image[at] ^ 1] {
                image[at] = value;
                for name in ["_main.id", "prefs.json", "missing"] {
                    let _ = littlefs1::read(&image, name);
                    let _ = littlefs1::read(&image[..at], name);
                }
            }
        }
    }
}
