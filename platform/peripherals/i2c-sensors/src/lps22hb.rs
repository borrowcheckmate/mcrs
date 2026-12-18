//! ST LPS22HB barometer (RAK1902), as the Arduino LPS22HB library reads it.
use super::{pressure, temperature};
use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use mcrs_repeater::platform::sensors::SensorReadings;

const ADDRESS: u8 = 0x5c;
const WHO_AM_I: u8 = 0x0f;
const ID: u8 = 0xb1;
const CTRL_REG2: u8 = 0x11;
/// Keeps register auto-increment on, so the outputs can be read at once.
const ONE_SHOT: u8 = 0x11;
const PRESS_OUT_XL: u8 = 0x28;
const POLLS: usize = 20;

pub(crate) async fn detect<I: I2c>(i2c: &mut I) -> bool {
    let mut id = [0];
    i2c.write_read(ADDRESS, &[WHO_AM_I], &mut id).await.is_ok() && id[0] == ID
}

pub(crate) async fn read<I: I2c, D: DelayNs>(
    i2c: &mut I,
    delay: &mut D,
    channel: u8,
    readings: &mut SensorReadings,
) -> Result<(), I::Error> {
    i2c.write(ADDRESS, &[CTRL_REG2, ONE_SHOT]).await?;
    let mut control = [ONE_SHOT];
    for _ in 0..POLLS {
        delay.delay_ms(5).await;
        i2c.write_read(ADDRESS, &[CTRL_REG2], &mut control).await?;
        if control[0] & 0x01 == 0 {
            break;
        }
    }
    if control[0] & 0x01 != 0 {
        return Ok(());
    }
    let mut data = [0; 5];
    i2c.write_read(ADDRESS, &[PRESS_OUT_XL], &mut data).await?;
    let raw_pressure = u32::from_le_bytes([data[0], data[1], data[2], 0]);
    // Signed, unlike the official library, which shows frost as 600 °C or more.
    let raw_temperature = i16::from_le_bytes([data[3], data[4]]);
    readings.push(channel, temperature(f32::from(raw_temperature) / 100.0));
    readings.push(channel, pressure(raw_pressure as f32 / 40960.0 * 10.0));
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mock::{Bus, NoDelay, Registers};
    use mcrs_repeater::platform::sensors::SensorValue;

    extern crate std;
    use std::vec::Vec;

    /// 1013.25 hPa and −5.50 °C.
    pub(crate) fn device() -> Registers {
        Registers::new(&[
            (WHO_AM_I, &[ID]),
            (PRESS_OUT_XL, &[0x00, 0x54, 0x3f, 0xda, 0xfd]),
        ])
        .self_clearing(CTRL_REG2, 0x01)
    }

    #[test]
    fn found_by_its_id_and_read_after_a_one_shot() {
        let mut bus = Bus::default();
        assert!(!embassy_futures::block_on(detect(&mut bus)));
        bus.attach(ADDRESS, device());
        assert!(embassy_futures::block_on(detect(&mut bus)));
        let mut readings = SensorReadings::default();
        embassy_futures::block_on(read(&mut bus, &mut NoDelay, 4, &mut readings)).unwrap();
        let values: Vec<_> = readings.iter().map(|r| r.value).collect();
        assert_eq!(
            values,
            [
                SensorValue::Temperature(-55),
                SensorValue::BarometricPressure(10132)
            ]
        );
    }

    #[test]
    fn a_conversion_that_never_ends_reports_nothing() {
        let mut bus = Bus::default();
        bus.attach(ADDRESS, Registers::new(&[(WHO_AM_I, &[ID])]));
        let mut readings = SensorReadings::default();
        embassy_futures::block_on(read(&mut bus, &mut NoDelay, 4, &mut readings)).unwrap();
        assert_eq!(readings.iter().count(), 0);
    }
}
