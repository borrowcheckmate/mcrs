//! Measures the viewer's scenes over many seeds, to compare two versions of the
//! repeater. `cargo xtask compare-mesh` runs both and prints the table.
use crate::{
    sim::{Firmware, Outcome},
    viewer::{SCENES, Scene},
};
use terp_protocol::{Packet, Payload};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

const RUNS: u32 = 200;
pub const METRICS: [&str; 4] = ["Delivered", "Time to cross", "Collisions", "Airtime"];

/// A message and everyone who got it. A discovery request and its replies count
/// as one message.
struct Message {
    from: usize,
    start: u64,
    last_delivery: u64,
    delivered: BTreeSet<(Vec<u8>, usize)>,
}

/// Percentage delivered, seconds until the last delivery of a message, receptions
/// lost to overlapping transmissions, and seconds of airtime the repeaters used.
fn measure(scene: &Scene, firmware: &[Firmware], seed: u32) -> [f64; 4] {
    let (mesh, _) = scene.play(firmware, seed);
    let transmitter = scene.transmitter();
    let sent = mesh.world.sent.borrow();
    let mut messages = BTreeMap::new();
    let (mut collisions, mut airtime_ms) = (0, 0);
    for index in mesh.started..sent.len() {
        let packet = &sent[index];
        if packet.from != transmitter {
            airtime_ms += packet.end - packet.start;
        }
        let payload = Packet::decode(&packet.bytes).unwrap().payload;
        let discovery = matches!(payload, Payload::Control(_));
        let payload = payload.encode().unwrap();
        let key = if discovery {
            Vec::new()
        } else {
            payload.clone()
        };
        let message = messages.entry(key).or_insert_with(|| Message {
            from: packet.from,
            start: packet.start,
            last_delivery: packet.start,
            delivered: BTreeSet::new(),
        });
        for node in 0..=transmitter {
            match mesh.world.outcome(node, index) {
                Some(Outcome::Received) => {}
                Some(Outcome::Collision | Outcome::Sending | Outcome::Faded) => {
                    collisions += 1;
                    continue;
                }
                None => continue,
            }
            // Replies are for whoever asked, anything else is for every other repeater.
            let wanted = if discovery {
                node == message.from
            } else {
                node != message.from && node != transmitter
            };
            if wanted && message.delivered.insert((payload.clone(), node)) {
                message.last_delivery = message.last_delivery.max(packet.end);
            }
        }
    }
    let delivered: usize = messages.values().map(|m| m.delivered.len()).sum();
    let crossing_ms: u64 = messages.values().map(|m| m.last_delivery - m.start).sum();
    [
        100.0 * delivered as f64 / scene.deliveries as f64,
        crossing_ms as f64 / 1000.0 / messages.len() as f64,
        f64::from(collisions),
        airtime_ms as f64 / 1000.0,
    ]
}

/// An average and its standard error.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Average {
    pub mean: f64,
    pub error: f64,
}

impl Average {
    pub fn of(values: &[f64]) -> Self {
        let count = values.len() as f64;
        let mean = values.iter().sum::<f64>() / count;
        let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (count - 1.0);
        Self {
            mean,
            error: (variance / count).sqrt(),
        }
    }

    fn show(self, metric: usize) -> String {
        match metric {
            0 => format!("{:.1}%", self.mean),
            1 if self.mean == 0.0 => "–".to_owned(),
            2 => format!("{:.1}", self.mean),
            _ => format!("{:.1} s", self.mean),
        }
    }

    /// Whether chance is an unlikely explanation for the difference.
    fn clearly_differs(self, other: Self) -> bool {
        (self.mean - other.mean).abs() > 3.0 * self.error.hypot(other.error)
    }
}

pub fn averages(scene: &Scene, firmware: &[Firmware]) -> [Average; 4] {
    let runs: Vec<_> = (0..RUNS)
        .map(|seed| measure(scene, firmware, seed))
        .collect();
    std::array::from_fn(|metric| {
        Average::of(&runs.iter().map(|run| run[metric]).collect::<Vec<_>>())
    })
}

type Results = Vec<[Average; 4]>;

fn to_text(results: &Results) -> String {
    let mut text = String::new();
    for average in results.iter().flatten() {
        writeln!(text, "{} {}", average.mean, average.error).unwrap();
    }
    text
}

fn from_text(text: &str) -> Results {
    let averages: Vec<_> = text
        .lines()
        .map(|line| {
            let (mean, error) = line.split_once(' ').unwrap();
            Average {
                mean: mean.parse().unwrap(),
                error: error.parse().unwrap(),
            }
        })
        .collect();
    averages
        .chunks(METRICS.len())
        .map(|row| row.try_into().unwrap())
        .collect()
}

fn table(before: &Results, after: &Results) -> String {
    let mut text = format!("| Mesh | {} |\n| --- |", METRICS.join(" | "));
    text.push_str(&" --- |".repeat(METRICS.len()));
    for ((scene, before), after) in SCENES.iter().zip(before).zip(after) {
        write!(text, "\n| {} |", scene.name).unwrap();
        for (metric, (before, after)) in before.iter().zip(after).enumerate() {
            let (old, new) = (before.show(metric), after.show(metric));
            if before.clearly_differs(*after) {
                write!(text, " **{old} → {new}** |").unwrap();
            } else if old != new {
                write!(text, " {old} → {new} |").unwrap();
            } else {
                write!(text, " {new} |").unwrap();
            }
        }
    }
    text
}

/// Writes the results to `MESH_AFTER`, and compares them with `MESH_BEFORE` if
/// that is set.
#[test]
#[ignore = "run by cargo xtask compare-mesh"]
fn compare() {
    let Ok(output) = std::env::var("MESH_AFTER") else {
        return;
    };
    let after: Results = SCENES
        .iter()
        .map(|scene| averages(scene, &[Firmware::Ours]))
        .collect();
    let text = match std::env::var("MESH_BEFORE") {
        Ok(path) => table(&from_text(&std::fs::read_to_string(path).unwrap()), &after),
        Err(_) => to_text(&after),
    };
    std::fs::write(output, text).unwrap();
}

/// Writes a table of this firmware and the official one to `MESH_AFTER`. When
/// it is built with the official settings, only the rows for that.
#[cfg(official)]
#[test]
#[ignore = "run by cargo xtask compare-official"]
fn official_table() {
    let setups: &[(&str, &[Firmware])] = if cfg!(terp_profile) {
        &[("This fork, official settings", &[Firmware::Ours])]
    } else {
        &[
            ("Official", &[Firmware::Official]),
            ("Half of each", &[Firmware::Official, Firmware::Ours]),
            ("This fork", &[Firmware::Ours]),
            ("Official, Dutch setup", &[Firmware::OfficialDutch]),
            ("This fork, Dutch setup", &[Firmware::OursDutch]),
            (
                "Half of each, Dutch setup",
                &[Firmware::OfficialDutch, Firmware::OursDutch],
            ),
        ]
    };
    let mut text = String::new();
    for scene in &SCENES {
        for (name, firmware) in setups {
            write!(text, "| {} | {name} |", scene.name).unwrap();
            for (metric, average) in averages(scene, firmware).into_iter().enumerate() {
                write!(text, " {} |", average.show(metric)).unwrap();
            }
            text.push('\n');
        }
    }
    std::fs::write(std::env::var("MESH_AFTER").unwrap(), text).unwrap();
}

#[test]
fn a_perfect_run_delivers_everything() {
    let line = SCENES.iter().find(|scene| scene.name == "Line").unwrap();
    let [delivered, seconds, collisions, airtime] = measure(line, &[Firmware::Ours], 1);
    assert_eq!((delivered, collisions), (100.0, 0.0));
    assert!(airtime > 0.0 && seconds > airtime / 4.0);
}

#[test]
fn only_clear_differences_stand_out() {
    let row = |mean| [Average { mean, error: 1.0 }; 4];
    let before = vec![row(10.0); SCENES.len()];
    assert_eq!(from_text(&to_text(&before)), before);
    assert!(!table(&before, &before).contains('→'));
    let noise = table(&before, &vec![row(11.0); SCENES.len()]);
    assert!(noise.contains(" 10.0% → 11.0% |") && !noise.contains("**"));
    assert!(table(&before, &vec![row(20.0); SCENES.len()]).contains("**10.0% → 20.0%**"));
}
