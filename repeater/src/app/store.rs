//! Keeps the settings in fixed slots in flash, where saving them can't run out
//! of room. A save writes another slot than the one with the newest settings,
//! so those survive a power cut and a failed write.
mod old;
pub mod partitions;
mod slots;
#[cfg(test)]
mod tests;

pub use slots::SLOT_LEN;

use super::{config::APP_CONFIG_KEY, settings_block};
use crate::platform::{Storage, storage::Error};
use alloc::{vec, vec::Vec};
use defmt::{info, warn};
use embedded_storage::nor_flash::NorFlash;

/// Where a board has its settings, and had them in earlier versions.
#[derive(Clone, Copy)]
enum Area {
    /// The pages that had LittleFS, ours or the official firmware's, and a
    /// spare slot before them that only holds settings while taking over.
    Nrf {
        spare: u32,
        start: u32,
        blocks: usize,
    },
    /// The partition with the slots, its sectors if it can have LittleFS, and
    /// where the official firmware has its files, as start and length.
    Esp {
        start: u32,
        old_blocks: Option<usize>,
        official: Option<(u32, u32)>,
    },
}

/// The settings file, in flash. Nothing is written until [`Self::open`].
pub struct SettingsStore<F> {
    flash: F,
    area: Area,
    slots: Vec<u32>,
    writable: bool,
    block: fn() -> Vec<u8>,
}

impl<F: NorFlash> SettingsStore<F> {
    /// For an nRF52840. `start` and `blocks` are the pages that had LittleFS,
    /// and `spare` is room for one slot that isn't in them.
    pub fn nrf(flash: F, spare: u32, start: u32, blocks: usize) -> Self {
        Self::new(
            flash,
            Area::Nrf {
                spare,
                start,
                blocks,
            },
            vec![start, start + SLOT_LEN],
        )
    }

    /// For an ESP32 partition at `start`, see [`partitions`]. `old_blocks` is
    /// its number of sectors, if an earlier version can have kept settings
    /// there. `official` is the start and length of the official firmware's
    /// files, which are only read.
    pub fn esp(
        flash: F,
        start: u32,
        old_blocks: Option<usize>,
        official: Option<(u32, u32)>,
    ) -> Self {
        // LittleFS has its superblock in the first two sectors, which also held
        // the settings of the format before it.
        let slots = (1..=4).map(|slot| start + slot * SLOT_LEN).collect();
        let area = Area::Esp {
            start,
            old_blocks,
            official,
        };
        Self::new(flash, area, slots)
    }

    fn new(flash: F, area: Area, slots: Vec<u32>) -> Self {
        Self {
            flash,
            area,
            slots,
            writable: false,
            block: settings_block::image,
        }
    }

    /// Takes over the settings of an earlier version, if the slots have none,
    /// and allows saving.
    pub fn open(&mut self) -> Result<(), Error> {
        if self.scan()?.1.is_none()
            && let Some(config) = self.old(None)?
        {
            // The first save can destroy where they were, so they need another
            // place to be first.
            if let Area::Nrf { spare, .. } = self.area
                && !old::spare_holds(&mut self.flash, spare, &config)?
            {
                slots::write(&mut self.flash, spare, 1, &config)?;
            }
            self.save(&config)?;
            info!("storage: took over old settings");
        }
        self.writable = true;
        // It holds the private key.
        if let Area::Nrf { spare, .. } = self.area
            && self.scan()?.1.is_some()
            && !self.is_erased(spare)?
            && self.flash.erase(spare, spare + SLOT_LEN).is_err()
        {
            warn!("storage: can't erase the spare slot");
        }
        Ok(())
    }

    /// The sequence number of each valid slot, and the one with the highest.
    /// That can't wrap: the flash wears out long before 2^32 saves.
    fn scan(&mut self) -> Result<(Vec<Option<u32>>, Option<slots::Slot>), Error> {
        let mut sequences = Vec::with_capacity(self.slots.len());
        let mut newest: Option<slots::Slot> = None;
        for &at in &self.slots {
            let slot = slots::read(&mut self.flash, at)?;
            sequences.push(slot.as_ref().map(|slot| slot.sequence));
            if let Some(slot) = slot
                && newest
                    .as_ref()
                    .is_none_or(|found| slot.sequence > found.sequence)
            {
                newest = Some(slot);
            }
        }
        Ok((sequences, newest))
    }

    fn save(&mut self, data: &[u8]) -> Result<(), Error> {
        let (sequences, newest) = self.scan()?;
        let Some(newest) = newest.map(|slot| slot.sequence) else {
            let at = self.first_slot()?;
            return slots::write(&mut self.flash, at, 1, data);
        };
        // An invalid slot, or else the oldest, so never the newest.
        let (&at, _) = self
            .slots
            .iter()
            .zip(&sequences)
            .min_by_key(|(_, sequence)| **sequence)
            .ok_or(Error::NotAvailable)?;
        let sequence = newest.checked_add(1).ok_or(Error::Corrupt)?;
        slots::write(&mut self.flash, at, sequence, data)
    }

    /// A slot that can be erased without losing the old settings, as these may
    /// still be needed if the write fails.
    fn first_slot(&mut self) -> Result<u32, Error> {
        if let Area::Nrf { start, .. } = self.area {
            // They are in the spare slot by now.
            return Ok(start);
        }
        let old = self.old(None)?;
        for index in 0..self.slots.len() {
            let at = self.slots[index];
            if self.old(Some(at)).is_ok_and(|seen| seen == old) {
                return Ok(at);
            }
        }
        Err(Error::NotAvailable)
    }

    fn is_erased(&mut self, at: u32) -> Result<bool, Error> {
        let mut buffer = [0; 256];
        for at in (at..at + SLOT_LEN).step_by(buffer.len()) {
            self.flash.read(at, &mut buffer).map_err(|_| Error::Io)?;
            if buffer.iter().any(|byte| *byte != 0xff) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl<F: NorFlash> Storage for SettingsStore<F> {
    fn read(&mut self, key: &str, buffer: &mut [u8]) -> Result<usize, Error> {
        if key != APP_CONFIG_KEY {
            return Err(Error::InvalidKey);
        }
        // Boot settings are read before `open`, and recovery firmware never
        // calls it.
        let config = match self.scan()?.1 {
            Some(slot) => slot.data,
            None => self.old(None)?.ok_or(Error::NotFound)?,
        };
        buffer
            .get_mut(..config.len())
            .ok_or(Error::BufferTooSmall)?
            .copy_from_slice(&config);
        Ok(config.len())
    }

    fn write_atomic(&mut self, key: &str, data: &[u8]) -> Result<(), Error> {
        if key != APP_CONFIG_KEY {
            return Err(Error::InvalidKey);
        }
        // New settings would replace those that are still to be taken over.
        if !self.writable {
            return Err(Error::NotAvailable);
        }
        self.save(data)
    }

    fn settings_block(&mut self) -> Vec<u8> {
        (self.block)()
    }
}
