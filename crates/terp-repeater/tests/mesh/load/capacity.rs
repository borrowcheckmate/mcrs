//! The highest rate of real messages at which most of them still arrive, for both
//! firmwares, against the theoretical limit of `table::limits`.
use super::{Attack, Load, Village, table};
use crate::sim::Firmware;
use std::fmt::Write;

const VILLAGES: [(Village, &str); 2] = [
    (Village::Phone, "One phone"),
    (Village::Spread, "Several places"),
];
/// Percentages of the real messages that must arrive.
const SHARES: [f64; 2] = [90.0, 75.0];
const LOWEST: u64 = 10;
const HIGHEST: u64 = 60;
/// The first sweep, before the rates in between are measured.
const STEP: u64 = 5;

/// Every rate of the sweep, for both firmwares.
pub fn cases() -> Vec<(Firmware, Load)> {
    VILLAGES
        .iter()
        .flat_map(|&(village, _)| {
            (LOWEST..=HIGHEST).flat_map(move |rate| {
                table::FIRMWARE
                    .map(|(_, firmware)| (firmware, table::load(village, rate, Attack::None, 0)))
            })
        })
        .collect()
}

/// The firmware's index in `table::FIRMWARE`, the village's in `VILLAGES`, and a rate.
type Point = (usize, usize, u64);

/// The percentage delivered at each point.
fn measure(points: &[Point]) -> Vec<f64> {
    let all = table::all_cases();
    let picked: Vec<_> = points
        .iter()
        .map(|&(firmware, village, rate)| {
            let firmware = table::FIRMWARE[firmware].1;
            let village = VILLAGES[village].0;
            all.iter()
                .position(|(kind, load)| {
                    *kind == firmware
                        && load.village == village
                        && load.real_per_minute == rate
                        && load.attack == Attack::None
                })
                .unwrap()
        })
        .collect();
    table::run(&picked)
        .iter()
        .map(|runs| table::mean(runs, |run| run.delivered).mean)
        .collect()
}

/// The highest rate before the first that delivers less than `share`, or `None`
/// when even the lowest does.
fn highest(delivered: &[(u64, f64)], share: f64) -> Option<u64> {
    let mut highest = None;
    for &(rate, value) in delivered {
        if value < share {
            break;
        }
        highest = Some(rate);
    }
    highest
}

fn shown(rate: Option<u64>) -> String {
    match rate {
        None => format!("under {LOWEST}"),
        Some(HIGHEST) => format!("{HIGHEST} or more"),
        Some(rate) => rate.to_string(),
    }
}

/// Writes the table to `MESH_AFTER`.
#[test]
#[ignore = "run by cargo xtask compare-official capacity"]
fn capacity() {
    let combos: Vec<(usize, usize)> = (0..table::FIRMWARE.len())
        .flat_map(|firmware| (0..VILLAGES.len()).map(move |village| (firmware, village)))
        .collect();
    let coarse: Vec<Point> = combos
        .iter()
        .flat_map(|&(firmware, village)| {
            (LOWEST..=HIGHEST)
                .step_by(STEP as usize)
                .map(move |rate| (firmware, village, rate))
        })
        .collect();
    let mut delivered: Vec<(Point, f64)> = coarse.iter().copied().zip(measure(&coarse)).collect();
    // Then every rate between the last coarse one that passes and the next.
    let mut fine: Vec<Point> = Vec::new();
    for &(firmware, village) in &combos {
        let sweep = sweep(&delivered, firmware, village);
        for share in SHARES {
            if let Some(rate) = highest(&sweep, share).filter(|&rate| rate < HIGHEST) {
                fine.extend((rate + 1..rate + STEP).map(|rate| (firmware, village, rate)));
            }
        }
    }
    fine.sort_unstable();
    fine.dedup();
    delivered.extend(fine.iter().copied().zip(measure(&fine)));

    let (_, limits) = table::limits();
    let mut text = format!(
        "Real messages a minute until fewer than 90% or 75% of them arrive, measured \
         from {LOWEST} to {HIGHEST}. The share of the limit is that of the lower of \
         the two theoretical limits below.\n\n\
         | Village | Firmware | 90% arrives up to | 75% arrives up to | Share of the limit, 90% |\n\
         | --- | --- | --- | --- | --- |\n"
    );
    for &(firmware, village) in &combos {
        let sweep = sweep(&delivered, firmware, village);
        let [at_90, at_75] = SHARES.map(|share| highest(&sweep, share));
        let (_, _, duty, channel) = limits[firmware];
        let share = match at_90 {
            Some(rate) => format!("{:.0}%", 100.0 * rate as f64 / duty.min(channel)),
            None => "–".to_owned(),
        };
        writeln!(
            text,
            "| {} | {} | {} | {} | {share} |",
            VILLAGES[village].1,
            table::FIRMWARE[firmware].0,
            shown(at_90),
            shown(at_75)
        )
        .unwrap();
    }
    for (name, airtime, duty, channel) in limits {
        writeln!(
            text,
            "\n{name}: {airtime} ms a packet, {duty:.0} a minute by duty cycle, {channel:.0} by channel."
        )
        .unwrap();
    }
    std::fs::write(std::env::var("MESH_AFTER").unwrap(), text).unwrap();
}

/// The measured rates of one firmware and village, lowest first.
fn sweep(delivered: &[(Point, f64)], firmware: usize, village: usize) -> Vec<(u64, f64)> {
    let mut sweep: Vec<_> = delivered
        .iter()
        .filter(|((f, v, _), _)| (*f, *v) == (firmware, village))
        .map(|&((_, _, rate), value)| (rate, value))
        .collect();
    sweep.sort_by_key(|point| point.0);
    sweep
}

#[test]
fn the_highest_rate_stops_at_the_first_that_fails() {
    let delivered = [(10, 99.0), (15, 91.0), (20, 89.0), (25, 92.0)];
    assert_eq!(highest(&delivered, 90.0), Some(15));
    assert_eq!(highest(&delivered, 99.5), None);
    assert_eq!(highest(&delivered, 50.0), Some(25));
}
