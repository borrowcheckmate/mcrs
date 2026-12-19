//! A flash whose power can fail halfway through a write or erase.
use crate::platform::storage::Error;
use embedded_storage::nor_flash::{ErrorType, NorFlash, ReadNorFlash};
use littlefs_rust::{BlockDevice, Config, Error as FsError, Result as FsResult};
use std::{cell::RefCell, rc::Rc, vec, vec::Vec};
extern crate std;

pub const PAGE: usize = 4096;

#[derive(Clone)]
struct State {
    bytes: Vec<u8>,
    /// The power fails during the write or erase after these.
    changes_left: usize,
    /// How much of that one is done, in quarters.
    quarters: usize,
    silent: bool,
}

/// Cloning gives another handle to the same flash.
#[derive(Clone)]
pub struct Flash(Rc<RefCell<State>>);

impl Flash {
    pub fn new(len: usize) -> Self {
        Self(Rc::new(RefCell::new(State {
            bytes: vec![0xff; len],
            changes_left: usize::MAX,
            quarters: 0,
            silent: false,
        })))
    }

    pub fn copy(&self) -> Self {
        Self(Rc::new(RefCell::new(self.0.borrow().clone())))
    }

    /// Calls `run` with a copy whose power fails during each change in turn,
    /// until `run` says that it got done.
    pub fn every_power_cut(&self, mut run: impl FnMut(Flash) -> bool) {
        for changes in 0.. {
            // Nothing, half, and all but the end of the change.
            let mut done = false;
            for quarters in [0, 2, 3] {
                let flash = self.copy();
                flash.0.borrow_mut().changes_left = changes;
                flash.0.borrow_mut().quarters = quarters;
                done = run(flash);
            }
            if done {
                return;
            }
        }
    }

    pub fn restore_power(&self) {
        self.0.borrow_mut().changes_left = usize::MAX;
    }

    pub fn stop_writing(&self, silent: bool) {
        self.0.borrow_mut().silent = silent;
    }

    pub fn byte(&self, at: usize) -> u8 {
        self.0.borrow().bytes[at]
    }

    pub fn set(&self, at: usize, value: u8) {
        self.0.borrow_mut().bytes[at] = value;
    }

    pub fn fill(&self, at: usize, data: &[u8]) {
        self.0.borrow_mut().bytes[at..at + data.len()].copy_from_slice(data);
    }

    pub fn is_erased(&self, at: usize, len: usize) -> bool {
        self.0.borrow().bytes[at..at + len]
            .iter()
            .all(|byte| *byte == 0xff)
    }

    pub fn range(&self, at: usize, len: usize) -> Vec<u8> {
        self.0.borrow().bytes[at..at + len].to_vec()
    }

    pub fn same(&self, other: &Self) -> bool {
        self.0.borrow().bytes == other.0.borrow().bytes
    }

    pub fn device(&self, start: u32, blocks: usize) -> Blocks {
        Blocks {
            flash: self.clone(),
            start: start as usize,
            blocks,
        }
    }

    fn change(&self, at: usize, len: usize, value: impl Fn(usize, u8) -> u8) -> Result<(), Error> {
        let mut state = self.0.borrow_mut();
        if state.silent {
            return Ok(());
        }
        let cut = state.changes_left == 0;
        let done = if cut { len * state.quarters / 4 } else { len };
        // Nothing happens after the cut.
        state.quarters = if cut { 0 } else { state.quarters };
        state.changes_left = state.changes_left.saturating_sub(1);
        for index in 0..done {
            let byte = &mut state.bytes[at + index];
            *byte = value(index, *byte);
        }
        if cut { Err(Error::Io) } else { Ok(()) }
    }
}

impl ErrorType for Flash {
    type Error = Error;
}

impl ReadNorFlash for Flash {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        let at = offset as usize;
        let state = self.0.borrow();
        let found = state.bytes.get(at..at + bytes.len()).ok_or(Error::Io)?;
        bytes.copy_from_slice(found);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.0.borrow().bytes.len()
    }
}

impl NorFlash for Flash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = PAGE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        let (from, to) = (from as usize, to as usize);
        assert!(from.is_multiple_of(PAGE) && to.is_multiple_of(PAGE));
        self.change(from, to - from, |_, _| 0xff)
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        assert!(offset.is_multiple_of(4) && bytes.len().is_multiple_of(4));
        self.change(offset as usize, bytes.len(), |index, old| {
            old & bytes[index]
        })
    }
}

/// The flash as the earlier versions' LittleFS saw it.
pub struct Blocks {
    flash: Flash,
    start: usize,
    blocks: usize,
}

impl BlockDevice for Blocks {
    fn config(&self) -> Config {
        Config {
            block_size: PAGE,
            block_count: self.blocks,
        }
    }

    fn read(&self, block: u32, offset: usize, out: &mut [u8]) -> FsResult<()> {
        let at = self.start + block as usize * PAGE + offset;
        out.copy_from_slice(&self.flash.0.borrow().bytes[at..at + out.len()]);
        Ok(())
    }

    fn prog(&mut self, block: u32, offset: usize, data: &[u8]) -> FsResult<()> {
        let at = self.start + block as usize * PAGE + offset;
        self.flash
            .change(at, data.len(), |index, old| old & data[index])
            .map_err(|_| FsError::Io)
    }

    fn erase(&mut self, block: u32) -> FsResult<()> {
        self.flash
            .change(self.start + block as usize * PAGE, PAGE, |_, _| 0xff)
            .map_err(|_| FsError::Io)
    }
}
