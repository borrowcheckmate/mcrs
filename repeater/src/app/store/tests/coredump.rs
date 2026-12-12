//! The core dump partition of the official table, which may hold a dump of the
//! official firmware.
use super::*;

const LEN: usize = 16 * PAGE;

/// Filled with what our older formats are recognised by.
fn dumped() -> Flash {
    let flash = Kind::Dump.blank();
    let junk: Vec<u8> = b"MCFSlittlefsMCSL"
        .iter()
        .copied()
        .cycle()
        .take(LEN)
        .collect();
    flash.fill(PARTITION as usize, &junk);
    flash.fill(OFFICIAL, ESP_IMAGE);
    flash
}

#[test]
fn takes_over_the_official_settings_over_a_core_dump() {
    let flash = dumped();
    let expected = read(&mut Kind::Dump.store(&flash)).unwrap();
    assert!(
        text(expected.clone())
            .lines()
            .any(|line| line == "node.name=Dak")
    );
    takes_over(Kind::Dump, &flash, &expected);
}

#[test]
fn saves_in_a_partition_with_a_core_dump() {
    // Without official files, so that there is nothing to take over.
    let flash = dumped();
    flash.fill(OFFICIAL, &[0xff; OFFICIAL_LEN]);
    let before = flash.copy();
    let mut store = Kind::Dump.open(&flash);
    assert_eq!(read(&mut store), Err(Error::NotFound));
    for count in 0..10 {
        save(&mut store, &settings(count, slots::MAX_LEN)).unwrap();
        assert_eq!(
            read(&mut Kind::Dump.open(&flash)).unwrap(),
            settings(count, 4096)
        );
    }
    // Only the eight sectors of the slots are written.
    let slots = 2 * PAGE;
    for (at, len) in [
        (PARTITION as usize, slots),
        (PARTITION as usize + 10 * PAGE, 6 * PAGE),
    ] {
        assert_eq!(flash.range(at, len), before.range(at, len));
    }

    before.every_power_cut(|cut| {
        let done = save(&mut Kind::Dump.open(&cut), b"node.name=New").is_ok();
        cut.restore_power();
        let found = read(&mut Kind::Dump.open(&cut));
        assert!(found == Err(Error::NotFound) || found.unwrap() == b"node.name=New");
        done
    });
}
