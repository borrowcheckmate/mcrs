//! Sensirion SHTC3 (RAK1901) and SHT4x, as the Adafruit SHTC3 and Sensirion
//! SHT4x libraries read them.
use super::{humidity, temperature};
use embedded_hal_async::{delay::DelayNs, i2c::I2c};
use mcrs_repeater::platform::sensors::SensorReadings;

const SHTC3: u8 = 0x70;
const SHTC3_WAKE: [u8; 2] = [0x35, 0x17];
const SHTC3_SLEEP: [u8; 2] = [0xb0, 0x98];
const SHTC3_RESET: [u8; 2] = [0x80, 0x5d];
const SHTC3_READ_ID: [u8; 2] = [0xef, 0xc8];
const SHTC3_MEASURE: [u8; 2] = [0x78, 0x66]; // normal mode, temperature first, no clock stretching

const SHT4X: u8 = 0x44;
const SHT4X_SERIAL: [u8; 1] = [0x89];
const SHT4X_MEASURE: [u8; 1] = [0xe0]; // lowest precision, as the official firmware asks

pub(crate) async fn detect_shtc3<I: I2c, D: DelayNs>(i2c: &mut I, delay: &mut D) -> bool {
    let mut id = [0; 3];
    let found = async {
        i2c.write(SHTC3, &SHTC3_WAKE).await?;
        delay.delay_us(250).await;
        i2c.write(SHTC3, &SHTC3_RESET).await?;
        delay.delay_ms(1).await;
        i2c.write_read(SHTC3, &SHTC3_READ_ID, &mut id).await
    }
    .await
    .is_ok()
        && u16::from_be_bytes([id[0], id[1]]) & 0x083f == 0x0807;
    if found {
        let _ = i2c.write(SHTC3, &SHTC3_SLEEP).await;
    }
    found
}

pub(crate) async fn read_shtc3<I: I2c, D: DelayNs>(
    i2c: &mut I,
    delay: &mut D,
    channel: u8,
    readings: &mut SensorReadings,
) -> Result<(), I::Error> {
    let mut data = [0; 6];
    i2c.write(SHTC3, &SHTC3_WAKE).await?;
    delay.delay_us(250).await;
    i2c.write(SHTC3, &SHTC3_MEASURE).await?;
    delay.delay_ms(13).await;
    let read = i2c.read(SHTC3, &mut data).await;
    // Sleep between readings to save power; the official firmware leaves it awake.
    let _ = i2c.write(SHTC3, &SHTC3_SLEEP).await;
    read?;
    if let Some((raw_temperature, raw_humidity)) = checked_words(&data) {
        let celsius = (((4375 * i32::from(raw_temperature)) >> 14) - 4500) as f32 / 100.0;
        let percent = ((625 * u32::from(raw_humidity)) >> 12) as f32 / 100.0;
        readings.push(channel, temperature(celsius));
        readings.push(channel, humidity(percent));
    }
    Ok(())
}

pub(crate) async fn detect_sht4x<I: I2c, D: DelayNs>(i2c: &mut I, delay: &mut D) -> bool {
    let mut serial = [0; 6];
    async {
        i2c.write(SHT4X, &SHT4X_SERIAL).await?;
        delay.delay_ms(10).await;
        i2c.read(SHT4X, &mut serial).await
    }
    .await
    .is_ok()
        && checked_words(&serial).is_some()
}

pub(crate) async fn read_sht4x<I: I2c, D: DelayNs>(
    i2c: &mut I,
    delay: &mut D,
    channel: u8,
    readings: &mut SensorReadings,
) -> Result<(), I::Error> {
    let mut data = [0; 6];
    i2c.write(SHT4X, &SHT4X_MEASURE).await?;
    delay.delay_ms(2).await;
    i2c.read(SHT4X, &mut data).await?;
    if let Some((raw_temperature, raw_humidity)) = checked_words(&data) {
        readings.push(
            channel,
            temperature(f32::from(raw_temperature) * 175.0 / 65535.0 - 45.0),
        );
        readings.push(
            channel,
            humidity(f32::from(raw_humidity) * 125.0 / 65535.0 - 6.0),
        );
    }
    Ok(())
}

/// Two big-endian words, each followed by its CRC.
fn checked_words(data: &[u8; 6]) -> Option<(u16, u16)> {
    (crc(&data[0..2]) == data[2] && crc(&data[3..5]) == data[5]).then(|| {
        (
            u16::from_be_bytes([data[0], data[1]]),
            u16::from_be_bytes([data[3], data[4]]),
        )
    })
}

fn crc(bytes: &[u8]) -> u8 {
    let mut crc = 0xff_u8;
    for byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x31
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mock::{Bus, Commands, NoDelay};
    use mcrs_repeater::platform::sensors::SensorValue;

    extern crate std;
    use std::vec::Vec;

    /// Two words with their CRCs.
    fn frame(first: u16, second: u16) -> [u8; 6] {
        let [a, b] = first.to_be_bytes();
        let [c, d] = second.to_be_bytes();
        [a, b, crc(&[a, b]), c, d, crc(&[c, d])]
    }

    pub(crate) fn shtc3() -> Commands {
        Commands::new(
            &[
                (&SHTC3_READ_ID, &[0x08, 0x87, 0x5b]),
                // 0x6666 is 24.99 °C, 0x8000 50% RH.
                (&SHTC3_MEASURE, &frame(0x6666, 0x8000)),
            ],
            &[],
        )
    }

    fn values(bus: &mut Bus, read: bool) -> Vec<SensorValue> {
        let mut readings = SensorReadings::default();
        embassy_futures::block_on(async {
            if read {
                read_shtc3(bus, &mut NoDelay, 3, &mut readings)
                    .await
                    .unwrap();
            } else {
                read_sht4x(bus, &mut NoDelay, 3, &mut readings)
                    .await
                    .unwrap();
            }
        });
        readings.iter().map(|r| r.value).collect()
    }

    #[test]
    fn crc_matches_the_datasheet_example() {
        assert_eq!(crc(&[0xbe, 0xef]), 0x92);
    }

    #[test]
    fn shtc3_is_found_by_its_id_and_read() {
        let mut bus = Bus::default();
        assert!(!embassy_futures::block_on(detect_shtc3(
            &mut bus,
            &mut NoDelay
        )));
        bus.attach(SHTC3, shtc3());
        assert!(embassy_futures::block_on(detect_shtc3(
            &mut bus,
            &mut NoDelay
        )));
        assert_eq!(
            values(&mut bus, true),
            [
                SensorValue::Temperature(249),
                SensorValue::RelativeHumidity(100)
            ]
        );
    }

    #[test]
    fn sht4x_is_found_by_its_serial_and_read() {
        let mut bus = Bus::default();
        bus.attach(
            SHT4X,
            Commands::new(
                &[
                    (&SHT4X_SERIAL, &frame(0x1234, 0x5678)),
                    // 0x8000 is 42.5 °C and 56.5% RH.
                    (&SHT4X_MEASURE, &frame(0x8000, 0x8000)),
                ],
                &[],
            ),
        );
        assert!(embassy_futures::block_on(detect_sht4x(
            &mut bus,
            &mut NoDelay
        )));
        assert_eq!(
            values(&mut bus, false),
            [
                SensorValue::Temperature(425),
                SensorValue::RelativeHumidity(113)
            ]
        );
    }

    #[test]
    fn a_bad_crc_reports_nothing() {
        let mut bus = Bus::default();
        let mut bad = frame(0x8000, 0x8000);
        bad[5] ^= 1;
        bus.attach(SHT4X, Commands::new(&[(&SHT4X_MEASURE, &bad)], &[]));
        assert!(values(&mut bus, false).is_empty());
    }
}
