//! Which run the viewer shows. One run can be lucky or unlucky in its timing,
//! so each firmware plays `RUNS` and shows the one nearest their median.
use super::{SCENES, Scene};
use crate::sim::{Firmware, Mesh};
use mcrs_protocol::Packet;

/// How many runs, with different seeds, the choice is made from.
pub const RUNS: u32 = 100;

/// The share of the repeaters that the phone's messages reached.
pub fn delivered(mesh: &Mesh, repeaters: usize) -> f64 {
    let sent = mesh.world.sent.borrow();
    let payload = |index: usize| Packet::decode(&sent[index].bytes).unwrap().payload.encode();
    let mut waves = 0;
    let mut reached = 0;
    for wave in (mesh.started..sent.len()).filter(|&index| sent[index].from == repeaters) {
        let message = payload(wave).unwrap();
        let copies: Vec<_> = (wave..sent.len())
            .filter(|&index| payload(index).unwrap() == message)
            .collect();
        waves += 1;
        reached += (0..repeaters)
            .filter(|&node| copies.iter().any(|&index| mesh.world.received(node, index)))
            .count();
    }
    match waves {
        0 => 0.0,
        _ => reached as f64 / (waves * repeaters) as f64,
    }
}

/// The index of the value nearest the median, the first of equals.
pub fn typical(values: &[f64]) -> usize {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = match sorted.len() % 2 {
        1 => sorted[sorted.len() / 2],
        _ => (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0,
    };
    (0..values.len())
        .min_by(|&a, &b| {
            let distance = |index: usize| (values[index] - median).abs();
            distance(a).total_cmp(&distance(b))
        })
        .unwrap()
}

impl Scene {
    /// What the phone delivered in each of `seeds`.
    pub fn deliveries(&self, firmware: Firmware, seeds: std::ops::RangeInclusive<u32>) -> Vec<f64> {
        let firmware = self.setup(firmware);
        seeds
            .map(|seed| delivered(&self.play(&[firmware], seed).0, self.transmitter()))
            .collect()
    }
}

/// Prints the share that the phone's messages reach in every scene, over
/// `MESH_SEEDS` seeds (100 if unset), for each firmware that is built in.
#[test]
#[ignore = "takes a while; run with --ignored"]
fn spread() {
    let seeds: u32 = std::env::var("MESH_SEEDS").map_or(100, |seeds| seeds.parse().unwrap());
    for scene in SCENES.iter().chain([&super::ATTACK]).chain(&super::ATTACKS) {
        for (name, firmware) in super::PLAYED {
            let runs = scene.deliveries(*firmware, 1..=seeds);
            let mean = runs.iter().sum::<f64>() / runs.len() as f64;
            let (low, high) = runs.iter().fold((1.0_f64, 0.0_f64), |(low, high), &run| {
                (low.min(run), high.max(run))
            });
            let deviation = (runs.iter().map(|run| (run - mean).powi(2)).sum::<f64>()
                / runs.len() as f64)
                .sqrt();
            println!(
                "{} | {name} | {:.1}% ± {:.1} | {:.1}%–{:.1}%",
                scene.name,
                100.0 * mean,
                100.0 * deviation,
                100.0 * low,
                100.0 * high
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typical_run_is_nearest_the_median() {
        assert_eq!(typical(&[0.9, 0.1, 0.5]), 2);
        assert_eq!(typical(&[0.2, 1.0, 0.4, 0.6]), 2);
        assert_eq!(typical(&[0.3, 0.3]), 0);
    }
}
