//! AHT10 and AHT20, as the Adafruit AHTX0 library reads them.
use super::{humidity, temperature};
use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use terp_repeater::platform::sensors::SensorReadings;

const ADDRESS: u8 = 0x38;
const SOFT_RESET: [u8; 1] = [0xba];
const CALIBRATE: [u8; 3] = [0xe1, 0x08, 0x00];
const MEASURE: [u8; 3] = [0xac, 0x33, 0x00];
const BUSY: u8 = 0x80;
const CALIBRATED: u8 = 0x08;
/// A measurement takes 80 ms; give up after 200.
const POLLS: usize = 20;

pub(crate) async fn detect<I: I2c, D: DelayNs>(i2c: &mut I, delay: &mut D) -> bool {
    async {
        delay.delay_ms(20).await;
        i2c.write(ADDRESS, &SOFT_RESET).await?;
        delay.delay_ms(20).await;
        wait(i2c, delay).await?;
        // Newer AHT20s may not acknowledge this.
        let _ = i2c.write(ADDRESS, &CALIBRATE).await;
        Ok::<_, I::Error>(wait(i2c, delay).await? & (BUSY | CALIBRATED) == CALIBRATED)
    }
    .await
    .unwrap_or(false)
}

pub(crate) async fn read<I: I2c, D: DelayNs>(
    i2c: &mut I,
    delay: &mut D,
    channel: u8,
    readings: &mut SensorReadings,
) -> Result<(), I::Error> {
    i2c.write(ADDRESS, &MEASURE).await?;
    if wait(i2c, delay).await? & BUSY != 0 {
        return Ok(());
    }
    let mut data = [0; 6];
    i2c.read(ADDRESS, &mut data).await?;
    let raw_humidity =
        (u32::from(data[1]) << 12) | (u32::from(data[2]) << 4) | (u32::from(data[3]) >> 4);
    let raw_temperature =
        (u32::from(data[3] & 0x0f) << 16) | (u32::from(data[4]) << 8) | u32::from(data[5]);
    readings.push(
        channel,
        temperature(raw_temperature as f32 * 200.0 / 1_048_576.0 - 50.0),
    );
    readings.push(channel, humidity(raw_humidity as f32 * 100.0 / 1_048_576.0));
    Ok(())
}

/// The last status, which is still busy if the chip never finished.
async fn wait<I: I2c, D: DelayNs>(i2c: &mut I, delay: &mut D) -> Result<u8, I::Error> {
    let mut status = [0];
    for _ in 0..POLLS {
        i2c.read(ADDRESS, &mut status).await?;
        if status[0] & BUSY == 0 {
            break;
        }
        delay.delay_ms(10).await;
    }
    Ok(status[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{Bus, Commands, NoDelay};
    use terp_repeater::platform::sensors::SensorValue;

    extern crate std;
    use std::vec::Vec;

    #[test]
    fn found_when_calibrated_and_read_like_adafruit() {
        let mut bus = Bus::default();
        // Status 0x18: calibrated and idle. Half scale is 50% RH and 50 °C.
        bus.attach(
            ADDRESS,
            Commands::new(
                &[(&MEASURE, &[0x18, 0x80, 0x00, 0x08, 0x00, 0x00])],
                &[0x18],
            ),
        );
        assert!(embassy_futures::block_on(detect(&mut bus, &mut NoDelay)));
        let mut readings = SensorReadings::default();
        embassy_futures::block_on(read(&mut bus, &mut NoDelay, 2, &mut readings)).unwrap();
        let values: Vec<_> = readings.iter().map(|r| r.value).collect();
        assert_eq!(
            values,
            [
                SensorValue::Temperature(500),
                SensorValue::RelativeHumidity(100)
            ]
        );
    }

    #[test]
    fn not_found_when_uncalibrated_or_always_busy() {
        for status in [0x00, 0x98] {
            let mut bus = Bus::default();
            bus.attach(ADDRESS, Commands::new(&[], &[status]));
            assert!(!embassy_futures::block_on(detect(&mut bus, &mut NoDelay)));
        }
    }
}
