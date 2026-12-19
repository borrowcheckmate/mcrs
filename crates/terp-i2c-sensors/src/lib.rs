//! I²C environment sensors that the official MeshCore firmware finds at start-up.
//!
//! The sensors are looked for once, at the first sample, in the order of the
//! official sensor table (`EnvironmentSensorManager.cpp`), and each one found
//! takes the next telemetry channel from 2. Values are converted as the
//! official firmware's libraries and Cayenne LPP convert them, so apps show the
//! same numbers. A sensor that is missing or fails is left out; it never stops
//! the repeater.
#![no_std]

use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use terp_repeater::platform::sensors::{SensorReadings, SensorValue, Sensors};

mod aht;
mod bosch;
mod lps22hb;
mod sensirion;

/// One of each kind this crate drives.
const MAX_SENSORS: usize = 6;
/// Channel 1 is the node itself.
const FIRST_CHANNEL: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sensor {
    Aht,
    Bme280(u8, bosch::Calibration),
    Bmp280(u8, bosch::Calibration),
    Shtc3,
    Sht4x,
    Lps22hb,
}

/// The sensors found on one I²C bus.
pub struct I2cSensors<I2C, D> {
    i2c: I2C,
    delay: D,
    found: Option<[Option<Sensor>; MAX_SENSORS]>,
}

impl<I2C: I2c, D: DelayNs> I2cSensors<I2C, D> {
    /// Takes the bus; nothing is sent until the first sample.
    pub fn new(i2c: I2C, delay: D) -> Self {
        Self {
            i2c,
            delay,
            found: None,
        }
    }

    async fn detect(&mut self) -> [Option<Sensor>; MAX_SENSORS] {
        let (i2c, delay) = (&mut self.i2c, &mut self.delay);
        let mut candidates: [Option<Sensor>; MAX_SENSORS] = [None; MAX_SENSORS];
        if aht::detect(i2c, delay).await {
            candidates[0] = Some(Sensor::Aht);
        }
        for address in bosch::ADDRESSES {
            if let Some(calibration) = bosch::detect(i2c, delay, address, bosch::Chip::Bme280).await
            {
                candidates[1] = Some(Sensor::Bme280(address, calibration));
                break;
            }
        }
        for address in bosch::ADDRESSES {
            if let Some(calibration) = bosch::detect(i2c, delay, address, bosch::Chip::Bmp280).await
            {
                candidates[2] = Some(Sensor::Bmp280(address, calibration));
                break;
            }
        }
        if sensirion::detect_shtc3(i2c, delay).await {
            candidates[3] = Some(Sensor::Shtc3);
        }
        if sensirion::detect_sht4x(i2c, delay).await {
            candidates[4] = Some(Sensor::Sht4x);
        }
        if lps22hb::detect(i2c).await {
            candidates[5] = Some(Sensor::Lps22hb);
        }
        candidates
    }

    async fn read(
        &mut self,
        sensor: Sensor,
        channel: u8,
        readings: &mut SensorReadings,
    ) -> Result<(), I2C::Error> {
        let (i2c, delay) = (&mut self.i2c, &mut self.delay);
        match sensor {
            Sensor::Aht => aht::read(i2c, delay, channel, readings).await,
            Sensor::Bme280(address, calibration) | Sensor::Bmp280(address, calibration) => {
                bosch::read(i2c, delay, address, &calibration, channel, readings).await
            }
            Sensor::Shtc3 => sensirion::read_shtc3(i2c, delay, channel, readings).await,
            Sensor::Sht4x => sensirion::read_sht4x(i2c, delay, channel, readings).await,
            Sensor::Lps22hb => lps22hb::read(i2c, delay, channel, readings).await,
        }
    }
}

impl<I2C: I2c, D: DelayNs> Sensors for I2cSensors<I2C, D> {
    async fn sample(&mut self, readings: &mut SensorReadings) {
        // Detection that was cancelled by the sample timeout starts over next time.
        let found = match self.found {
            Some(found) => found,
            None => {
                let found = self.detect().await;
                self.found = Some(found);
                found
            }
        };
        for (channel, sensor) in (FIRST_CHANNEL..).zip(found.into_iter().flatten()) {
            // A failed read keeps its channel, as in the official firmware.
            let _ = self.read(sensor, channel, readings).await;
        }
    }
}

// Cayenne LPP's float encoder multiplies and truncates toward zero; `as` does the same.
fn temperature(celsius: f32) -> SensorValue {
    SensorValue::Temperature((celsius * 10.0) as i16)
}

fn humidity(percent: f32) -> SensorValue {
    SensorValue::RelativeHumidity((percent * 2.0).clamp(0.0, 200.0) as u8)
}

fn pressure(hpa: f32) -> SensorValue {
    SensorValue::BarometricPressure((hpa * 10.0) as u16)
}

#[cfg(test)]
mod mock;

#[cfg(test)]
mod tests {
    use super::*;
    use mock::{Bus, Commands, Registers};

    extern crate std;
    use std::vec::Vec;

    fn sample(sensors: &mut I2cSensors<Bus, mock::NoDelay>) -> Vec<(u8, SensorValue)> {
        let mut readings = SensorReadings::default();
        embassy_futures::block_on(sensors.sample(&mut readings));
        readings.iter().map(|r| (r.channel, r.value)).collect()
    }

    #[test]
    fn an_empty_bus_reports_nothing_and_is_not_scanned_again() {
        let bus = Bus::default();
        let mut sensors = I2cSensors::new(bus.clone(), mock::NoDelay);
        assert!(sample(&mut sensors).is_empty());
        let transfers = bus.transfers();
        assert!(transfers > 0);
        assert!(sample(&mut sensors).is_empty());
        assert_eq!(bus.transfers(), transfers);
    }

    #[test]
    fn channels_follow_the_official_table_order() {
        let bus = Bus::default();
        bus.attach(0x5c, lps22hb::tests::device());
        bus.attach(0x70, sensirion::tests::shtc3());
        bus.attach(0x76, bosch::tests::bmp280());
        let mut sensors = I2cSensors::new(bus, mock::NoDelay);
        let readings = sample(&mut sensors);
        let channels: Vec<_> = readings
            .iter()
            .map(|(channel, value)| (*channel, value.lpp_type()))
            .collect();
        assert_eq!(
            channels,
            [
                (2, 103), // BMP280 temperature
                (2, 115), // pressure
                (2, 121), // altitude
                (3, 103), // SHTC3
                (3, 104),
                (4, 103), // LPS22HB
                (4, 115),
            ]
        );
    }

    #[test]
    fn a_sensor_that_fails_later_keeps_its_channel_and_others_still_report() {
        let bus = Bus::default();
        bus.attach(0x70, sensirion::tests::shtc3());
        bus.attach(0x5c, lps22hb::tests::device());
        let mut sensors = I2cSensors::new(bus.clone(), mock::NoDelay);
        assert_eq!(sample(&mut sensors).len(), 4);
        bus.detach(0x70);
        let readings = sample(&mut sensors);
        assert_eq!(readings.len(), 2);
        assert!(readings.iter().all(|(channel, _)| *channel == 3));
    }

    #[test]
    fn garbage_from_a_device_is_not_taken_for_a_sensor() {
        let bus = Bus::default();
        // Something at every address the sensors use, answering only zeros or ones.
        for address in [0x38, 0x44, 0x5c, 0x70, 0x76, 0x77] {
            bus.attach(address, Registers::new(&[]));
        }
        let mut sensors = I2cSensors::new(bus.clone(), mock::NoDelay);
        assert!(sample(&mut sensors).is_empty());
        let bus = Bus::default();
        for address in [0x38, 0x44, 0x5c, 0x70, 0x76, 0x77] {
            bus.attach(address, Commands::new(&[], &[0xff; 32]));
        }
        let mut sensors = I2cSensors::new(bus, mock::NoDelay);
        assert!(sample(&mut sensors).is_empty());
    }

    #[test]
    fn values_are_truncated_like_cayenne_lpp() {
        assert_eq!(temperature(23.49), SensorValue::Temperature(234));
        assert_eq!(temperature(-0.99), SensorValue::Temperature(-9));
        assert_eq!(humidity(50.4), SensorValue::RelativeHumidity(100));
        assert_eq!(humidity(-2.0), SensorValue::RelativeHumidity(0));
        assert_eq!(humidity(103.0), SensorValue::RelativeHumidity(200));
        assert_eq!(pressure(1013.25), SensorValue::BarometricPressure(10132));
    }
}
