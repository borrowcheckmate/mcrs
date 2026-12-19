//! The serial update protocol of Adafruit's nRF52 bootloader, as `tools/dfu.mjs`
//! and `adafruit-nrfutil dfu serial` speak it for an application. The packet
//! format and the waits follow that tool, see `tools/LICENSE-nrfutil`:
//! https://github.com/adafruit/Adafruit_nRF52_nrfutil/blob/master/nordicsemi/dfu/dfu_transport_serial.py

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const INIT: u32 = 1;
const START: u32 = 3;
const DATA: u32 = 4;
const STOP: u32 = 5;
const APPLICATION: u32 = 4;
const CHUNK: usize = 512;
const PAGE: usize = 4096;
// What nrfutil allows the chip per page of flash, with its processor stopped.
const ERASE_MS: f64 = 89.7;
const WRITE_MS: f64 = 102.4;
const TRIES: usize = 3;

/// Where an update stopped. Before `Transfer` nothing on the board changed.
#[derive(Debug, PartialEq)]
pub enum Stage {
    Start,
    Transfer,
    /// Everything was sent, but the board didn't restart: the bootloader
    /// keeps waiting, so the update can be sent again.
    Restart,
}

/// The CRC-16 of the bootloader's packets and of the image in the init
/// packet: CRC-16/CCITT-FALSE, which crc16_compute of the Nordic SDK is.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One packet as it goes over the wire: header, payload and CRC, in SLIP.
pub fn frame(sequence: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    // Data integrity and reliable packet, this number and the next.
    let mut packet = vec![
        sequence | (((sequence + 1) % 8) << 3) | 0xc0,
        14 | ((len as u8 & 0x0f) << 4),
        (len >> 4) as u8,
    ];
    packet.push(0u8.wrapping_sub(packet[0].wrapping_add(packet[1]).wrapping_add(packet[2])));
    packet.extend_from_slice(payload);
    let crc = crc16(&packet);
    packet.extend_from_slice(&crc.to_le_bytes());
    let mut wire = vec![0xc0];
    for byte in packet {
        match byte {
            0xc0 => wire.extend_from_slice(&[0xdb, 0xdc]),
            0xdb => wire.extend_from_slice(&[0xdb, 0xdd]),
            b => wire.push(b),
        }
    }
    wire.push(0xc0);
    wire
}

/// The payloads of an update in order, each with the wait after it.
pub fn messages(bin: &[u8], dat: &[u8]) -> Vec<(Vec<u8>, Duration)> {
    let ms = |ms: f64| Duration::from_micros((ms * 1000.0) as u64);
    let erase = ((bin.len() / PAGE + 1) as f64 * ERASE_MS).max(500.0);
    let mut all = vec![(
        words(&[START, APPLICATION, 0, 0, bin.len() as u32]),
        ms(erase),
    )];
    let mut init = words(&[INIT]);
    init.extend_from_slice(dat);
    init.extend_from_slice(&[0, 0]);
    all.push((init, Duration::ZERO));
    let chunks = bin.len().div_ceil(CHUNK);
    for (i, chunk) in bin.chunks(CHUNK).enumerate() {
        let mut payload = words(&[DATA]);
        payload.extend_from_slice(chunk);
        // A page is written after every eighth, and after the last.
        let after =
            if i % 8 == 0 { WRITE_MS } else { 0.0 } + if i == chunks - 1 { WRITE_MS } else { 0.0 };
        all.push((payload, ms(after)));
    }
    all.push((words(&[STOP]), Duration::ZERO));
    all
}

/// How long the board may take to restart after the last packet.
fn activate(len: usize) -> Duration {
    let pages = (len / PAGE + 1) as f64;
    Duration::from_micros(((pages * (ERASE_MS + WRITE_MS) + 5000.0) * 1000.0) as u64)
}

/// What the port did while we waited.
enum Heard {
    /// The number the bootloader expects next.
    Ack(u8),
    Nothing,
    Lost,
}

fn listen<P: Read>(port: &mut P, within: Duration) -> Heard {
    let deadline = Instant::now() + within;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64];
    while Instant::now() < deadline {
        match port.read(&mut chunk) {
            Ok(0) => return Heard::Lost,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            Err(_) => return Heard::Lost,
        }
        let mut ends = bytes
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == 0xc0)
            .map(|(i, _)| i);
        if let (Some(start), Some(_)) = (ends.next(), ends.next()) {
            let mut first = bytes[start + 1];
            if first == 0xdb {
                first = if bytes.get(start + 2) == Some(&0xdc) {
                    0xc0
                } else {
                    0xdb
                };
            }
            return Heard::Ack((first >> 3) & 7);
        }
    }
    Heard::Nothing
}

/// Sends an application and its init packet to a board in update mode, and
/// waits until it restarts. The bootloader only restarts when the CRC of
/// what it wrote is right. `progress` hears the packets sent and the total.
pub fn transfer<P: Read + Write>(
    port: &mut P,
    bin: &[u8],
    dat: &[u8],
    ack: Duration,
    sleep: &dyn Fn(Duration),
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(), Stage> {
    let all = messages(bin, dat);
    let mut stage = Stage::Start;
    for (index, (payload, after)) in all.iter().enumerate() {
        let sequence = ((index + 1) % 8) as u8;
        let data = frame(sequence, payload);
        let mut answered = false;
        // The bootloader drops a packet it had already, so sending again is safe.
        for _ in 0..TRIES {
            // A port that is gone gives no answer either.
            let _ = port.write_all(&data).and_then(|()| port.flush());
            if let Heard::Ack(next) = listen(port, ack) {
                answered = next == (sequence + 1) % 8;
            }
            if answered {
                break;
            }
        }
        // The board may restart before the answer to the last packet arrives.
        if !answered && index < all.len() - 1 {
            return Err(stage);
        }
        stage = Stage::Transfer;
        progress(index + 1, all.len());
        if !after.is_zero() {
            sleep(*after);
        }
    }
    let deadline = Instant::now() + activate(bin.len());
    while Instant::now() < deadline {
        if let Heard::Lost = listen(port, Duration::from_millis(200)) {
            return Ok(());
        }
    }
    Err(Stage::Restart)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A bootloader that checks packets as `tools/simulated-bootloader.mjs` does.
    /// `deaf` lists packets lost on the way, counted from 0.
    struct Bootloader {
        expected: u8,
        incoming: Vec<u8>,
        out: VecDeque<u8>,
        image: Vec<u8>,
        init: Vec<u8>,
        size: usize,
        seen: usize,
        deaf: Vec<usize>,
        restarted: bool,
        silent: bool,
    }

    impl Bootloader {
        fn new() -> Self {
            Self {
                expected: 1,
                incoming: Vec::new(),
                out: VecDeque::new(),
                image: Vec::new(),
                init: Vec::new(),
                size: 0,
                seen: 0,
                deaf: Vec::new(),
                restarted: false,
                silent: false,
            }
        }

        fn packet(&mut self, slip: &[u8]) {
            let mut raw = Vec::new();
            let mut it = slip.iter();
            while let Some(&b) = it.next() {
                raw.push(if b == 0xdb {
                    if *it.next().unwrap() == 0xdc {
                        0xc0
                    } else {
                        0xdb
                    }
                } else {
                    b
                });
            }
            let seen = self.seen;
            self.seen += 1;
            if self.deaf.contains(&seen) || self.silent {
                return;
            }
            let (body, crc) = raw.split_at(raw.len() - 2);
            assert_eq!(
                crc16(body),
                u16::from_le_bytes([crc[0], crc[1]]),
                "packet CRC"
            );
            assert_eq!(
                body[0..4].iter().fold(0u8, |a, b| a.wrapping_add(*b)),
                0,
                "header checksum"
            );
            let len = usize::from(body[1] >> 4) | usize::from(body[2]) << 4;
            let payload = &body[4..];
            assert_eq!(payload.len(), len);
            if body[0] & 7 == self.expected {
                self.expected = (self.expected + 1) % 8;
                let kind = u32::from_le_bytes(payload[..4].try_into().unwrap());
                match kind {
                    START => {
                        self.size = u32::from_le_bytes(payload[16..20].try_into().unwrap()) as usize
                    }
                    INIT => self.init = payload[4..payload.len() - 2].to_vec(),
                    DATA => self.image.extend_from_slice(&payload[4..]),
                    STOP => {
                        let crc = u16::from_le_bytes(
                            self.init[self.init.len() - 2..].try_into().unwrap(),
                        );
                        self.restarted = self.image.len() == self.size && crc16(&self.image) == crc;
                    }
                    _ => panic!("unknown packet"),
                }
            }
            let mut ack = vec![self.expected << 3, 0, 0];
            ack.push(0u8.wrapping_sub(ack[0]));
            self.out.extend([0xc0].into_iter().chain(ack).chain([0xc0]));
        }
    }

    impl Write for Bootloader {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            for &b in buf {
                if b == 0xc0 {
                    if !self.incoming.is_empty() {
                        let slip = std::mem::take(&mut self.incoming);
                        self.packet(&slip);
                    }
                } else {
                    self.incoming.push(b);
                }
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Bootloader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(b) = self.out.pop_front() {
                buf[0] = b;
                return Ok(1);
            }
            if self.restarted {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Err(io::ErrorKind::TimedOut.into())
        }
    }

    fn package(len: usize) -> (Vec<u8>, Vec<u8>) {
        let bin: Vec<u8> = (0..len)
            .map(|i| (i * 7 % 251) as u8 | if i % 97 == 0 { 0xc0 } else { 0 })
            .collect();
        // Versions, no SoftDevice requirement list but one entry, and the CRC.
        let mut dat = vec![
            0x52, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1, 0, 0xfe, 0xff,
        ];
        dat.extend_from_slice(&crc16(&bin).to_le_bytes());
        (bin, dat)
    }

    fn send(boot: &mut Bootloader, bin: &[u8], dat: &[u8]) -> Result<(), Stage> {
        transfer(
            boot,
            bin,
            dat,
            Duration::from_millis(20),
            &|_| {},
            &mut |_, _| {},
        )
    }

    #[test]
    fn a_whole_image_arrives_and_the_board_restarts() {
        let (bin, dat) = package(5000);
        let mut boot = Bootloader::new();
        assert_eq!(send(&mut boot, &bin, &dat), Ok(()));
        assert_eq!(boot.image, bin);
    }

    #[test]
    fn lost_packets_are_sent_again() {
        let (bin, dat) = package(3000);
        let mut boot = Bootloader::new();
        boot.deaf = vec![0, 3, 4];
        assert_eq!(send(&mut boot, &bin, &dat), Ok(()));
        assert_eq!(boot.image, bin);
    }

    #[test]
    fn a_silent_bootloader_stops_before_anything_changed() {
        let (bin, dat) = package(1000);
        let mut boot = Bootloader::new();
        boot.silent = true;
        assert_eq!(send(&mut boot, &bin, &dat), Err(Stage::Start));
    }

    #[test]
    fn a_wrong_crc_keeps_the_bootloader_waiting() {
        let (bin, mut dat) = package(1000);
        let at = dat.len() - 1;
        dat[at] ^= 1;
        let mut boot = Bootloader::new();
        let result = transfer(
            &mut boot,
            &bin,
            &dat,
            Duration::from_millis(20),
            &|_| {},
            &mut |_, _| {},
        );
        assert_eq!(result, Err(Stage::Restart));
    }

    #[test]
    fn frames_are_the_bytes_dfu_mjs_sends() {
        // node -e "import('./tools/dfu.mjs').then(m => console.log([...m.frame(1, Uint8Array.from([3,0,0xc0,0xdb]))]))"
        assert_eq!(frame(1, &[3, 0, 0xc0, 0xdb]), FROM_JS);
    }

    const FROM_JS: [u8; 14] = [
        192, 209, 78, 0, 225, 3, 0, 219, 220, 219, 221, 175, 201, 192,
    ];
}
