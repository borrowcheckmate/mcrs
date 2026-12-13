//! Reads the settings where earlier versions, and the official firmware, had
//! them. Nothing here writes.
use super::{Area, SLOT_LEN, SettingsStore, slots};
use crate::{
    app::{
        config::{APP_CONFIG_KEY, AppConfig},
        official::{OfficialFiles, littlefs1, spiffs},
    },
    platform::storage::Error,
};
use alloc::{format, string::String, vec, vec::Vec};
use core::cell::RefCell;
use defmt::{error, warn};
use embedded_storage::nor_flash::NorFlash;
use littlefs_rust::{BlockDevice, Config, Error as FsError, Filesystem, FilesystemOptions};

const BLOCK_SIZE: usize = 4096;
/// The official firmware uses all pages up to the bootloader.
const OFFICIAL_LEN: usize = 7 * BLOCK_SIZE;

impl<F: NorFlash> SettingsStore<F> {
    /// The old settings, if there are any. `hidden` is the address of a slot to
    /// read as erased, to see whether they depend on it.
    pub(super) fn old(&mut self, hidden: Option<u32>) -> Result<Option<Vec<u8>>, Error> {
        let block = (self.block)();
        match self.area {
            Area::Nrf {
                spare,
                start,
                blocks,
            } => nrf(&mut self.flash, spare, start, blocks, &block),
            Area::Esp {
                start,
                old_blocks,
                official,
            } => {
                // A core dump must not be seen as settings, or block saving.
                if let Some(blocks) = old_blocks
                    && let Some(config) = esp(&mut self.flash, start, blocks, hidden)?
                {
                    return Ok(Some(config));
                }
                Ok(official.and_then(|area| official_esp(&mut self.flash, area, &block)))
            }
        }
    }
}

/// Whether the spare slot already has `config`, so that it must not be erased
/// to write it there.
pub(super) fn spare_holds(
    flash: &mut impl NorFlash,
    spare: u32,
    config: &[u8],
) -> Result<bool, Error> {
    let slot = slots::read(flash, spare)?.map(|slot| slot.data);
    Ok(slot.as_deref() == Some(config) || converted(flash, spare)?.as_deref() == Some(config))
}

fn nrf(
    flash: &mut impl NorFlash,
    spare: u32,
    start: u32,
    blocks: usize,
    block: &[u8],
) -> Result<Option<Vec<u8>>, Error> {
    // A takeover that lost power.
    if let Some(slot) = slots::read(flash, spare)? {
        return Ok(Some(slot.data));
    }
    let device = Blocks::new(flash, start, blocks, None);
    let ours = match Filesystem::mount_device_with_options(&device, options()) {
        Ok(files) => match app_config(&files) {
            Ok(config) => Some(config),
            Err(FsError::Io) => return Err(Error::Io),
            // Without settings the repeater would change identity at every
            // boot, so a damaged file doesn't stop it from saving new ones.
            Err(_) => {
                warn!("storage: the old settings are damaged");
                Some(None)
            }
        },
        Err(FsError::Io) => return Err(Error::Io),
        Err(_) => None,
    };
    if let Some(Some(config)) = ours {
        return Ok(Some(config));
    }
    if let Some(config) = converted(flash, spare)? {
        return Ok(Some(config));
    }
    if ours.is_some() {
        return Ok(None);
    }
    let mut pages = vec![0; OFFICIAL_LEN];
    flash.read(start, &mut pages).map_err(|_| Error::Io)?;
    let official = official_settings(block, |name| littlefs1::read(&pages, name));
    Ok(official.map(String::into_bytes))
}

/// A failure to read them must not stop the repeater from starting.
fn official_esp(
    flash: &mut impl NorFlash,
    (start, len): (u32, u32),
    block: &[u8],
) -> Option<Vec<u8>> {
    official_settings(block, |name| {
        let dir = if name == "_main.id" { "/identity" } else { "" };
        spiffs::read(flash, start, len, &format!("{dir}/{name}"))
    })
    .map(String::into_bytes)
}

/// What earlier versions left in the spare area when a takeover lost power: a
/// magic, length and checksum, and then the converted official settings.
fn converted(flash: &mut impl NorFlash, spare: u32) -> Result<Option<Vec<u8>>, Error> {
    let mut header = [0; 12];
    flash.read(spare, &mut header).map_err(|_| Error::Io)?;
    let word =
        |at| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    let (len, check) = (word(4) as usize, word(8));
    if header[..4] != *b"MCRS" || len > slots::MAX_LEN {
        return Ok(None);
    }
    let mut config = vec![0; len];
    flash.read(spare + 12, &mut config).map_err(|_| Error::Io)?;
    Ok((littlefs1::crc(&config) == check).then_some(config))
}

fn official_settings(
    block: &[u8],
    mut file: impl FnMut(&str) -> Result<Vec<u8>, Error>,
) -> Option<String> {
    let mut read = |name: &str| match file(name) {
        Ok(file) => file,
        Err(Error::NotFound) => Vec::new(),
        Err(_) => {
            warn!("storage: can't read {} of the official firmware", name);
            Vec::new()
        }
    };
    let identity = read("_main.id");
    // Without it there is no official firmware.
    if identity.is_empty() {
        return None;
    }
    let files = OfficialFiles {
        identity: &identity,
        prefs: &read("prefs.json"),
        old_prefs: &read("com_prefs"),
        regions: &read("regions2"),
        contacts: &read("s_contacts"),
    };
    let Some((mut config, lost)) = AppConfig::import_official(&files) else {
        error!("storage: the official firmware's private key is damaged");
        return None;
    };
    for setting in &lost {
        warn!("storage: not taken over: {}", setting.as_str());
    }
    if let Err(reason) = config.apply_settings_block(block) {
        warn!("storage: settings in the image not used: {}", reason);
    }
    Some(config.export_config(false))
}

fn esp(
    flash: &mut impl NorFlash,
    start: u32,
    blocks: usize,
    hidden: Option<u32>,
) -> Result<Option<Vec<u8>>, Error> {
    // The format before LittleFS: one record, at the start of the partition.
    let mut header = [0; 20];
    flash.read(start, &mut header).map_err(|_| Error::Io)?;
    if header.starts_with(b"MCFS") {
        let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
        if header[4] != 1
            || header[5] as usize != APP_CONFIG_KEY.len()
            || len > slots::MAX_LEN
            || header[12..] != *APP_CONFIG_KEY.as_bytes()
        {
            return Err(Error::Corrupt);
        }
        let mut config = vec![0; len];
        flash.read(start + 20, &mut config).map_err(|_| Error::Io)?;
        return Ok(Some(config));
    }
    let device = Blocks::new(flash, start, blocks, hidden);
    match Filesystem::mount_device_with_options(&device, options()) {
        Ok(files) => app_config(&files).map_err(|_| Error::Corrupt),
        Err(FsError::Io) => Err(Error::Io),
        // A damaged filesystem must not be overwritten. Anything else, such as
        // an empty partition or a half-written first slot, has no settings.
        Err(_) => {
            let mut block = vec![0; BLOCK_SIZE];
            for index in 0..2 {
                device.read(index, 0, &mut block).map_err(|_| Error::Io)?;
                if block.windows(8).any(|bytes| bytes == b"littlefs") {
                    return Err(Error::Corrupt);
                }
            }
            Ok(None)
        }
    }
}

fn app_config(files: &Filesystem) -> Result<Option<Vec<u8>>, FsError> {
    let len = match files.stat(APP_CONFIG_KEY) {
        Ok(entry) => entry.size as usize,
        Err(FsError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if len > slots::MAX_LEN {
        return Err(FsError::Corrupt);
    }
    let mut config = vec![0; len];
    if files.read_file_into(APP_CONFIG_KEY, &mut config)? != len {
        return Err(FsError::Corrupt);
    }
    Ok(Some(config))
}

/// As earlier versions made the filesystem.
pub(super) fn options() -> FilesystemOptions {
    FilesystemOptions {
        read_size: 1,
        prog_size: 4,
        cache_size: 256,
        lookahead_size: 8,
        block_cycles: Some(500),
        ..FilesystemOptions::default()
    }
}

/// Flash as LittleFS sees it, for reading only.
struct Blocks<'a, F> {
    flash: RefCell<&'a mut F>,
    start: u32,
    count: usize,
    hidden: Option<u32>,
}

impl<'a, F: NorFlash> Blocks<'a, F> {
    fn new(flash: &'a mut F, start: u32, count: usize, hidden: Option<u32>) -> Self {
        Self {
            flash: RefCell::new(flash),
            start,
            count,
            hidden,
        }
    }
}

impl<F: NorFlash> BlockDevice for Blocks<'_, F> {
    fn config(&self) -> Config {
        Config {
            block_size: BLOCK_SIZE,
            block_count: self.count,
        }
    }

    fn read(&self, block: u32, offset: usize, buffer: &mut [u8]) -> littlefs_rust::Result<()> {
        let in_block = offset
            .checked_add(buffer.len())
            .is_some_and(|end| end <= BLOCK_SIZE);
        if block as usize >= self.count || !in_block {
            return Err(FsError::OutOfBounds);
        }
        let at = self.start + block * BLOCK_SIZE as u32 + offset as u32;
        if self
            .hidden
            .is_some_and(|hidden| (hidden..hidden + SLOT_LEN).contains(&at))
        {
            buffer.fill(0xff);
            return Ok(());
        }
        self.flash
            .borrow_mut()
            .read(at, buffer)
            .map_err(|_| FsError::Io)
    }

    fn prog(&mut self, _: u32, _: usize, _: &[u8]) -> littlefs_rust::Result<()> {
        Err(FsError::Io)
    }

    fn erase(&mut self, _: u32) -> littlefs_rust::Result<()> {
        Err(FsError::Io)
    }
}
