use super::*;
use crate::{
    app::config::AppConfig,
    platform::{Storage, storage},
};
use alloc::{format, string::String, vec::Vec};

struct Disk {
    saved: Option<Vec<u8>>,
    block: Vec<u8>,
}

impl Storage for Disk {
    fn read(&mut self, _: &str, buffer: &mut [u8]) -> Result<usize, storage::Error> {
        let file = self.saved.as_ref().ok_or(storage::Error::NotFound)?;
        buffer[..file.len()].copy_from_slice(file);
        Ok(file.len())
    }

    fn write_atomic(&mut self, _: &str, data: &[u8]) -> Result<(), storage::Error> {
        self.saved = Some(data.to_vec());
        Ok(())
    }

    fn settings_block(&mut self) -> Vec<u8> {
        self.block.clone()
    }
}

fn block(text: &str) -> Vec<u8> {
    filled(text.as_bytes()).unwrap()
}

fn disk(text: &str) -> Disk {
    Disk {
        saved: None,
        block: block(text),
    }
}

fn start(disk: &mut Disk) -> AppConfig {
    AppConfig::load_or_create(disk, AppConfig::generated_defaults([7; 32]))
}

fn has(config: &AppConfig, line: &str) -> bool {
    config
        .export_config(false)
        .lines()
        .any(|found| found == line)
}

#[test]
fn a_tool_can_fill_the_block_from_its_layout() {
    let block = block("123456789");
    assert_eq!(block.len(), 4124);
    assert_eq!(block[..16], *b"MCRS\xf1SETTINGS\x8b\x2e\xd4");
    assert_eq!(block[16..24], [1, 0, 0, 0, 9, 0, 0, 0]);
    // The well-known check value of CRC-32.
    assert_eq!(block[24..28], 0xcbf4_3926_u32.to_le_bytes());
    assert_eq!(&block[28..37], b"123456789");
    assert_eq!(text(&block), Ok("123456789"));
    assert_eq!(filled(&[b'#'; TEXT_CAPACITY + 1]), None);
}

#[test]
fn a_normal_image_has_an_empty_block() {
    let image = image();
    assert_eq!(image[20..], [0; 8 + TEXT_CAPACITY]);
    assert_eq!(text(&image), Ok(""));
    assert_eq!(filled(b"").unwrap(), image);
}

#[test]
fn a_damaged_block_is_not_used() {
    let good = block("node.name=Filled\n");
    let damaged = |at: usize, byte: u8| {
        let mut block = good.clone();
        block[at] = byte;
        block
    };
    for (block, reason) in [
        (damaged(0, b'X'), "wrong marker"),
        (damaged(16, 2), "unknown format version"),
        // One byte more than the block holds, and then far more.
        (damaged(21, 0x10), "wrong length"),
        (damaged(23, 0xff), "wrong length"),
        (damaged(24, !good[24]), "wrong checksum"),
        (damaged(28, b'N'), "wrong checksum"),
        (filled(b"node.name=\xff\n").unwrap(), "not UTF-8"),
        (good[..40].to_vec(), "wrong length"),
        (Vec::new(), "wrong marker"),
    ] {
        assert_eq!(text(&block), Err(reason));
        let mut config = AppConfig::generated_defaults([7; 32]);
        let before = config.export_config(false);
        assert_eq!(config.apply_settings_block(&block), Err(reason));
        assert_eq!(config.export_config(false), before);
    }
}

#[test]
fn a_wrong_setting_or_private_key_refuses_the_whole_block() {
    let key = "01".repeat(32);
    for line in [
        "colour=blue",
        "radio.spreading_factor=13",
        "no equals sign",
        "version=2",
        &format!("identity.seed={key}"),
        &format!("identity.expanded={key}{key}"),
    ] {
        let mut config = AppConfig::generated_defaults([7; 32]);
        let before = config.export_config(false);
        let block = block(&format!("node.name=Filled\n{line}\n"));
        assert_eq!(
            config.apply_settings_block(&block),
            Err("a setting is wrong or unknown"),
            "{line}"
        );
        assert_eq!(config.export_config(false), before);
    }
}

#[test]
fn settings_that_can_not_be_saved_refuse_the_block() {
    let acl: String = (0..52)
        .map(|admin| format!("acl.{admin:064x}=admin\n"))
        .collect();
    assert!(acl.len() <= TEXT_CAPACITY);
    let mut config = AppConfig::generated_defaults([7; 32]);
    assert_eq!(
        config.apply_settings_block(&block(&acl)),
        Err("its settings are too long to save")
    );
}

#[test]
fn a_new_repeater_saves_the_block_and_keeps_it_without_one() {
    let mut disk = disk("# Mine\nversion=1\nnode.name=Filled\nremote.password=secret=1\n");
    let config = start(&mut disk);
    assert_eq!(config.node_name(), "Filled");
    assert_eq!(config.remote_cli_password(), "secret=1");

    // An update with a normal image.
    disk.block = image();
    let config = start(&mut disk);
    assert_eq!(config.node_name(), "Filled");
    assert_eq!(config.remote_cli_password(), "secret=1");
}

#[test]
fn saved_settings_win_from_another_block() {
    let mut disk = disk(
        "node.name=First\nacl.0101010101010101010101010101010101010101010101010101010101010101=admin\n",
    );
    let mut config = start(&mut disk);
    config.set_acl(&"01".repeat(32), "unset").unwrap();
    config.save(&mut disk).unwrap();
    // A start may write the regions back in another order.
    start(&mut disk);
    let saved = disk.saved.clone();

    disk.block = block("node.name=Second\ntier=3\n");
    let config = start(&mut disk);
    assert_eq!(config.node_name(), "First");
    assert_eq!(config.tier(), 0);
    assert_eq!(config.acl().role(&[1; 32]), None);
    assert_eq!(disk.saved, saved);
}

#[test]
fn the_block_applies_again_after_erasing_the_settings() {
    let mut disk = disk("node.name=Filled\nusb.console=false\n");
    AppConfig::save_unprovisioned(&mut disk).unwrap();
    assert!(!AppConfig::load_console_enabled(&mut disk));
    assert_eq!(start(&mut disk).node_name(), "Filled");
}

#[test]
fn erased_settings_from_before_the_rename_still_count_as_erased() {
    let mut disk = disk("node.name=Filled\n");
    disk.saved = Some(b"# MCRS app.conf\nversion=1\n".to_vec());
    assert_eq!(start(&mut disk).node_name(), "Filled");
}

#[test]
fn boot_settings_come_from_the_block_before_anything_is_saved() {
    let mut disk = disk("usb.console=false\nlowvoltage.enabled=true\n");
    assert!(!AppConfig::load_console_enabled(&mut disk));
    assert!(AppConfig::load_lowvoltage(&mut disk).enabled);
    assert_eq!(disk.saved, None);
}

#[cfg(not(terp_profile))]
#[test]
fn a_block_with_regions_brings_all_of_them() {
    let config = start(&mut disk("node.name=Filled\n"));
    assert!(has(&config, "region.bx=true"));
    assert!(has(&config, "region.default=nl"));

    let config = start(&mut disk("region.default=bx\n"));
    assert!(has(&config, "region.bx=true"));
    assert!(has(&config, "region.default=bx"));

    let config = start(&mut disk("region.uk=true\nregion.default=uk\n"));
    assert!(has(&config, "region.uk=true"));
    assert!(!config.export_config(false).contains("region.nl="));
}

/// The size of [`TEXT_CAPACITY`]: every setting, as many regions as there can
/// be, with long names, and sixteen admins.
#[test]
fn a_full_dutch_setup_fits() {
    let mut full: String = include_str!("../../../../../profiles/defaults.conf")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .filter(|line| cfg!(feature = "mqtt") || !line.starts_with("mqtt."))
        .map(|line| format!("{line}\n"))
        .collect();
    full += &format!(
        "node.name={}\nowner.info={}\nremote.password={}\n",
        "n".repeat(31),
        "o".repeat(119),
        "p".repeat(64),
    );
    full += "identity.lat=52.000000\nidentity.lon=5.000000\n";
    full += &format!(
        "wifi.ssid={}\nwifi.pass={}\n",
        "s".repeat(32),
        "w".repeat(63)
    );
    full += "region.default=nl\nregion.*=false\nregion.eu=true\nregion.bx=true\nregion.nl=true\n";
    for province in [
        "dr", "fl", "fr", "ge", "gr", "li", "nb", "nh", "ov", "ut", "ze", "zh",
    ] {
        full += &format!("region.nl-{province}=true\n");
    }
    for place in 0..17 {
        full += &format!("region.nl-ut-a-long-place-{place:02}=true\n");
    }
    for admin in 0..16 {
        full += &format!("acl.{admin:064x}=admin\n");
    }
    let mut config = AppConfig::generated_defaults([7; 32]);
    config.apply_settings_block(&block(&full)).unwrap();
    assert!(has(&config, "region.nl-ut-a-long-place-16=true"));
    let saved = config.export_config(false).len();
    extern crate std;
    std::println!("text {} saved {saved}", full.len());
}
