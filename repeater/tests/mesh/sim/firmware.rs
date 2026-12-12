//! The firmwares a simulated node can run, and the settings they get.
use super::{SimPlatform, SimRadio, World, random_seed};
use crate::console::SimConsole;
use mcrs_repeater::{
    Repeater,
    platform::{
        NoBattery, NoButton, NoDisplay, Storage,
        led::NoLed,
        sensors::{SensorReadings, Sensors},
        storage,
    },
};
use std::{cell::Cell, future::pending, rc::Rc};

/// The firmware a simulated node runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Firmware {
    Ours,
    /// Ours with the regions of the Dutch setup.
    OursDutch,
    /// The official repeater with its default settings.
    #[cfg(official)]
    Official,
    /// The official repeater with the Dutch setup.
    #[cfg(official)]
    OfficialDutch,
}

impl Firmware {
    /// The same firmware with the Dutch setup.
    pub fn in_dutch_setup(self) -> Self {
        match self {
            Self::Ours | Self::OursDutch => Self::OursDutch,
            #[cfg(official)]
            Self::Official | Self::OfficialDutch => Self::OfficialDutch,
        }
    }

    pub fn is_dutch(self) -> bool {
        match self {
            Self::Ours => false,
            Self::OursDutch => true,
            #[cfg(official)]
            Self::Official => false,
            #[cfg(official)]
            Self::OfficialDutch => true,
        }
    }
}

/// Saved settings without regions, as a new repeater starts with some and most
/// messages in the tests have none.
pub const NO_REGIONS: &str = "region.*=true";
/// The regions of a new repeater. With our defaults, that is the Dutch setup.
pub const DUTCH_REGIONS: &str = include_str!("../../../../profiles/new-repeater.conf");
/// The same setup, as commands for the official repeater.
#[cfg(official)]
pub const DUTCH_COMMANDS: &str = include_str!("../official/dutch.txt");

struct SimStorage(&'static str);

impl Storage for SimStorage {
    fn read(&mut self, _: &str, buffer: &mut [u8]) -> Result<usize, storage::Error> {
        let settings = self.0.as_bytes();
        buffer[..settings.len()].copy_from_slice(settings);
        Ok(settings.len())
    }

    fn write_atomic(&mut self, _: &str, _: &[u8]) -> Result<(), storage::Error> {
        Ok(())
    }
}

struct NoSensors;

impl Sensors for NoSensors {
    async fn sample(&mut self, _readings: &mut SensorReadings) {}
}

pub async fn run_repeater(
    world: Rc<World>,
    node: usize,
    seed: u32,
    mut console: SimConsole,
    settings: &'static str,
) {
    let platform = SimPlatform {
        world: world.clone(),
        node,
        seed,
        random: Cell::new(random_seed(seed, node)),
    };
    let mut radio = SimRadio::new(world, node);
    Repeater::new(
        platform,
        SimStorage(settings),
        &mut radio,
        &mut console,
        &mut NoDisplay,
        &mut NoButton,
        &mut NoBattery,
        &mut NoSensors,
        &mut NoLed,
    )
    .run(false, pending::<()>(), || {})
    .await;
}
