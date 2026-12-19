//! The firmwares a simulated node can run, and the settings they get.
use super::{SimPlatform, SimRadio, World, random_seed};
use crate::console::SimConsole;
use terp_repeater::{
    Repeater,
    app::{config::AppConfig, settings_block},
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
    /// Ours as installed: nothing saved yet, and an image with this text filled
    /// into its block of settings.
    Filled(&'static str),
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
            Self::Filled(_) => self,
            #[cfg(official)]
            Self::Official | Self::OfficialDutch => Self::OfficialDutch,
        }
    }

    pub fn is_dutch(self) -> bool {
        match self {
            Self::Ours | Self::Filled(_) => false,
            Self::OursDutch => true,
            #[cfg(official)]
            Self::Official => false,
            #[cfg(official)]
            Self::OfficialDutch => true,
        }
    }

    /// Whether it is this firmware rather than the official one.
    pub fn is_ours(self) -> bool {
        matches!(self, Self::Ours | Self::OursDutch | Self::Filled(_))
    }
}

/// Saved settings without regions, as a new repeater starts with some and most
/// messages in the tests have none.
pub const NO_REGIONS: &str = "region.*=true";
/// The regions of a new repeater. With our defaults, that is the Dutch setup.
pub const DUTCH_REGIONS: &str = include_str!("../../../../../profiles/new-repeater.conf");
/// The same setup, as commands for the official repeater.
#[cfg(official)]
pub const DUTCH_COMMANDS: &str = include_str!("../official/dutch.txt");

/// What a node finds in flash and in its image.
pub enum SimStorage {
    Saved(&'static str),
    Filled(&'static str),
}

impl Storage for SimStorage {
    fn read(&mut self, _: &str, buffer: &mut [u8]) -> Result<usize, storage::Error> {
        let Self::Saved(settings) = self else {
            return Err(storage::Error::NotFound);
        };
        // Every setting, as a real repeater saves them: one that is missing gets
        // the default of an old version. The identity comes from the platform.
        let defaults = AppConfig::generated_defaults([0; 32]).export_config(false);
        let mut saved: String = defaults
            .lines()
            .filter(|line| !line.starts_with("identity.") && !line.starts_with("node.name="))
            .flat_map(|line| [line, "\n"])
            .collect();
        saved.push_str(settings);
        let settings = saved.as_bytes();
        buffer[..settings.len()].copy_from_slice(settings);
        Ok(settings.len())
    }

    fn write_atomic(&mut self, _: &str, _: &[u8]) -> Result<(), storage::Error> {
        Ok(())
    }

    fn settings_block(&mut self) -> Vec<u8> {
        match self {
            Self::Saved(_) => settings_block::image(),
            Self::Filled(text) => settings_block::filled(text.as_bytes()).unwrap(),
        }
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
    storage: SimStorage,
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
        storage,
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
