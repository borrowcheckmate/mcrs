//! The files a board is installed from: a flat image out of the ELF, UF2 for
//! the drive of an nRF bootloader, and the DFU package for its Bluetooth and
//! serial updates.

/// The bytes the bootloader writes to flash, from the loaded segments of an
/// ELF, as `objcopy -O binary` makes them: from the lowest load address, with
/// gaps filled with zeros.
pub fn flat(elf: &[u8]) -> Result<Vec<u8>, String> {
    let bad = || "not a 32-bit little-endian ELF".to_owned();
    if elf.get(..6) != Some(&[0x7f, b'E', b'L', b'F', 1, 1]) {
        return Err(bad());
    }
    let word = |at: usize| -> Result<usize, String> {
        let b = elf.get(at..at + 4).ok_or_else(bad)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let half = |at: usize| -> Result<usize, String> {
        let b = elf.get(at..at + 2).ok_or_else(bad)?;
        Ok(usize::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let (table, size, count) = (word(28)?, half(42)?, half(44)?);
    let mut segments = Vec::new();
    for i in 0..count {
        let at = table + i * size;
        // PT_LOAD with bytes in the file; .bss and the stack have none.
        if word(at)? == 1 && word(at + 16)? > 0 {
            let (offset, address, length) = (word(at + 4)?, word(at + 12)?, word(at + 16)?);
            let bytes = elf.get(offset..offset + length).ok_or_else(bad)?;
            segments.push((address, bytes));
        }
    }
    let start = segments
        .iter()
        .map(|s| s.0)
        .min()
        .ok_or("no loaded segments")?;
    let end = segments
        .iter()
        .map(|(a, b)| a + b.len())
        .max()
        .unwrap_or(start);
    let mut image = vec![0; end - start];
    for (address, bytes) in segments {
        image[address - start..][..bytes.len()].copy_from_slice(bytes);
    }
    Ok(image)
}

/// An application at `base` as UF2, for the drive of the Adafruit bootloader.
pub fn uf2(bin: &[u8], base: u32) -> Result<Vec<u8>, String> {
    if base != 0x26000 && base != 0x27000 {
        return Err("expected S140 application base 0x26000 or 0x27000".into());
    }
    // Where the settings start, in crates/terp-nrf52840/memory.x.
    if bin.is_empty() || bin.len() > 0xED000 - base as usize {
        return Err("application is empty or overlaps the LittleFS region".into());
    }
    let count = bin.len().div_ceil(256) as u32;
    let mut out = Vec::with_capacity(count as usize * 512);
    for (index, chunk) in bin.chunks(256).enumerate() {
        let index = index as u32;
        let header = [
            0x0A32_4655,
            0x9E5D_5157,
            0x2000,
            base + index * 256,
            256,
            index,
            count,
            0xADA5_2840,
        ];
        header
            .iter()
            .for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
        out.extend_from_slice(chunk);
        out.resize(out.len() + 256 - chunk.len(), 0xff);
        out.extend_from_slice(&[0; 220]);
        out.extend_from_slice(&0x0AB1_6F30u32.to_le_bytes());
    }
    Ok(out)
}

/// CRC-16/CCITT-FALSE, as the bootloader checks the firmware with.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
    for &byte in data {
        crc = crc.rotate_left(8) ^ u16::from(byte);
        crc ^= (crc & 0xff) >> 4;
        crc ^= crc << 12;
        crc ^= (crc & 0xff) << 5;
    }
    crc
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The legacy DFU package of `adafruit-nrfutil dfu genpkg --dev-type 0x0052
/// --application <name>.bin`: the same entries and init packet, stored.
pub fn dfu_package(bin: &[u8], name: &str) -> Vec<u8> {
    let crc = crc16(bin);
    let mut dat = Vec::new();
    for half in [0x52u16, 0xffff] {
        dat.extend_from_slice(&half.to_le_bytes());
    }
    dat.extend_from_slice(&u32::MAX.to_le_bytes());
    for half in [1u16, 0xfffe, crc] {
        dat.extend_from_slice(&half.to_le_bytes());
    }
    let manifest = format!(
        r#"{{
    "manifest": {{
        "application": {{
            "bin_file": "{name}.bin",
            "dat_file": "{name}.dat",
            "init_packet_data": {{
                "application_version": 4294967295,
                "device_revision": 65535,
                "device_type": 82,
                "firmware_crc16": {crc},
                "softdevice_req": [
                    65534
                ]
            }}
        }},
        "dfu_version": 0.5
    }}
}}"#
    );
    stored_zip(&[
        (&format!("{name}.dat"), &dat),
        (&format!("{name}.bin"), bin),
        ("manifest.json", manifest.as_bytes()),
    ])
}

/// A zip of entries without compression, dated 2026-01-01 so builds repeat.
fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    const DATE: u16 = (46 << 9) | (1 << 5) | 1;
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let offset = out.len() as u32;
        let fields = |out: &mut Vec<u8>| {
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&DATE.to_le_bytes());
            out.extend_from_slice(&crc32(data).to_le_bytes());
            for _ in 0..2 {
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            }
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
        };
        out.extend_from_slice(b"PK\x03\x04");
        fields(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02\x14\x00");
        fields(&mut central);
        // Comment length, disk, internal attributes; then a file of mode 0644.
        central.extend_from_slice(&[0; 6]);
        central.extend_from_slice(&[0, 0, 0xa4, 0x81]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (at, size, count) = (out.len() as u32, central.len() as u32, entries.len() as u16);
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crcs_match_their_check_values() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn uf2_blocks_carry_the_address_and_count() {
        let out = uf2(&[7; 300], 0x26000).unwrap();
        assert_eq!(out.len(), 1024);
        assert_eq!(&out[12..16], &0x26000u32.to_le_bytes()[..]);
        assert_eq!(&out[512 + 12..512 + 16], &0x26100u32.to_le_bytes()[..]);
        assert_eq!(&out[24..28], &2u32.to_le_bytes()[..], "block count");
        assert_eq!(out[512 + 32 + 44], 0xff, "padding after the 300 bytes");
        assert!(uf2(&[0; 4], 0x20000).is_err());
        assert!(uf2(&vec![0; 0xED000 - 0x26000 + 1], 0x26000).is_err());
    }

    #[test]
    fn a_package_has_the_init_packet_of_genpkg() {
        let bin = [1u8, 2, 3];
        let zip = dfu_package(&bin, "terp-rak4631");
        let dat = &zip[30 + "terp-rak4631.dat".len()..][..14];
        let mut expected = vec![
            0x52, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1, 0, 0xfe, 0xff,
        ];
        expected.extend_from_slice(&crc16(&bin).to_le_bytes());
        assert_eq!(dat, &expected[..]);
        // Every entry of the central directory points at its local header.
        let word = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) as usize;
        let half = |at: usize| usize::from(u16::from_le_bytes([zip[at], zip[at + 1]]));
        let end = zip.len() - 22;
        assert_eq!(&zip[end..end + 4], b"PK\x05\x06");
        let (mut at, mut names) = (word(end + 16), Vec::new());
        for _ in 0..half(end + 10) {
            assert_eq!(&zip[at..at + 4], b"PK\x01\x02");
            let (length, local) = (half(at + 28), word(at + 42));
            assert_eq!(&zip[local..local + 4], b"PK\x03\x04");
            assert_eq!(
                zip[local + 30..local + 30 + length],
                zip[at + 46..at + 46 + length]
            );
            names.push(String::from_utf8(zip[at + 46..at + 46 + length].to_vec()).unwrap());
            at += 46 + length;
        }
        assert_eq!(at, end, "the directory ends where its end record says");
        assert_eq!(
            names,
            ["terp-rak4631.dat", "terp-rak4631.bin", "manifest.json"]
        );
    }

    #[test]
    fn a_flat_image_starts_at_the_lowest_segment() {
        // Two loaded segments with a gap, and one without file bytes (.bss).
        let mut elf = vec![0x7f, b'E', b'L', b'F', 1, 1];
        elf.resize(52, 0);
        elf[28..32].copy_from_slice(&52u32.to_le_bytes());
        elf[42..44].copy_from_slice(&32u16.to_le_bytes());
        elf[44..46].copy_from_slice(&3u16.to_le_bytes());
        let data_at = 52 + 3 * 32;
        for (kind, offset, address, length) in [
            (1u32, data_at, 0x26004u32, 2u32),
            (1, data_at + 2, 0x26000, 2),
            (1, 0, 0x2000_0000, 0),
        ] {
            for w in [kind, offset as u32, address, address, length, length, 0, 0] {
                elf.extend_from_slice(&w.to_le_bytes());
            }
        }
        elf.extend_from_slice(&[0xaa, 0xbb, 0x11, 0x22]);
        assert_eq!(flat(&elf).unwrap(), [0x11, 0x22, 0, 0, 0xaa, 0xbb]);
        assert!(flat(b"not an elf").is_err());
    }
}
