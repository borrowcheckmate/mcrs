//! Runs the cases of the benchmark for both firmwares and prints them.
use super::{Attack, Load, Measured, airtime_ms, chart, measure};
use crate::{compare::Average, sim::Firmware, viewer::ATTACK};
use mcrs_repeater::app::config::AppConfig;
use std::{
    fmt::Write,
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const FIRMWARE: [(&str, Firmware); 2] = [
    ("Official", Firmware::OfficialDutch),
    ("This fork", Firmware::OursDutch),
];
const SEEDS: u32 = 5;
const WARMUP_MS: u64 = 6 * 3_600_000;
const MEASURE_MS: u64 = 3_600_000;
const WINDOW_MS: u64 = 300_000;
/// Real messages a minute as traffic rises, and during the attacks.
const RATES: [u64; 9] = [5, 10, 15, 17, 19, 21, 25, 30, 45];
const BUSY: u64 = 5;
/// Spam a minute. 25 is about what one radio may send within its duty cycle.
const ATTACK_RATES: [u64; 3] = [10, 25, 100];
/// A recording of an hour and 40 minutes of the mesh, which fits in the memory of
/// every board, and of all of it, which doesn't.
const ATTACKS: [(Attack, &str); 5] = [
    (Attack::Junk, "Junk"),
    (Attack::Advert, "Adverts of one node"),
    (Attack::Nodes, "Adverts of new nodes"),
    (Attack::Replay(500), "Replays of 500 messages"),
    (Attack::Replay(usize::MAX), "Replays of everything"),
];

fn load(real_per_minute: u64, attack: Attack, attack_per_minute: u64) -> Load {
    Load {
        real_per_minute,
        attack,
        attack_per_minute,
        warmup_ms: WARMUP_MS,
        measure_ms: MEASURE_MS,
        window_ms: WINDOW_MS,
    }
}

/// Every case with its firmware, the throughput ones first.
fn cases() -> Vec<(Firmware, Load)> {
    RATES
        .iter()
        .map(|&rate| load(rate, Attack::None, 0))
        .chain(ATTACKS.iter().flat_map(|&(attack, _)| {
            ATTACK_RATES
                .iter()
                .map(move |&rate| load(BUSY, attack, rate))
        }))
        .flat_map(|kind| FIRMWARE.map(|(_, firmware)| (firmware, kind)))
        .collect()
}

/// Measures the case and seed in `MESH_JOB`, for `run`.
#[test]
#[ignore = "run by table"]
fn job() {
    let Ok(job) = std::env::var("MESH_JOB") else {
        return;
    };
    let job: u32 = job.parse().unwrap();
    let (firmware, load) = cases()[(job / SEEDS) as usize];
    let run = measure(firmware, load, job % SEEDS);
    println!(
        "\nmeasured {} {} {} {}",
        run.delivered, run.delay, run.airtime, run.messages
    );
}

fn run_job(job: usize) -> Measured {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["load::table::job", "--exact", "--ignored", "--nocapture"])
        .env("MESH_JOB", job.to_string())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let line = text.lines().find_map(|line| line.strip_prefix("measured "));
    let values: Vec<f64> = line
        .unwrap_or_else(|| panic!("job {job} failed: {text}"))
        .split(' ')
        .map(|value| value.parse().unwrap())
        .collect();
    Measured {
        delivered: values[0],
        delay: values[1],
        airtime: values[2],
        messages: values[3] as usize,
    }
}

/// Measures the picked cases with every seed, on all processors. Each run is its
/// own process, as the firmware's queues share one lock within a process.
fn run(picked: &[usize]) -> Vec<Vec<Measured>> {
    let seeds = SEEDS as usize;
    let jobs = picked.len() * seeds;
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![None; jobs]);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(|| {
                loop {
                    let job = next.fetch_add(1, Ordering::Relaxed);
                    if job >= jobs {
                        break;
                    }
                    let result = run_job(picked[job / seeds] * seeds + job % seeds);
                    results.lock().unwrap()[job] = Some(result);
                }
            });
        }
    });
    let results: Vec<_> = results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect();
    results.chunks(SEEDS as usize).map(<[_]>::to_vec).collect()
}

fn mean(runs: &[Measured], value: fn(&Measured) -> f64) -> Average {
    Average::of(&runs.iter().map(value).collect::<Vec<_>>())
}

/// The columns of both firmwares for one kind of traffic.
fn columns(results: &[Vec<Measured>]) -> String {
    results
        .iter()
        .map(|runs| {
            format!(
                " {:.1}% | {:.1} s | {:.1}% |",
                mean(runs, |run| run.delivered).mean,
                mean(runs, |run| run.delay).mean,
                mean(runs, |run| run.airtime).mean
            )
        })
        .collect()
}

fn header(first: &str) -> String {
    let mut text = format!("| {first} |");
    for (name, _) in FIRMWARE {
        write!(text, " {name}: delivered | delay | airtime |").unwrap();
    }
    text + "\n|" + &" --- |".repeat(1 + 3 * FIRMWARE.len())
}

/// What no repeater can do better than: every one of them sends every message
/// once, within its duty cycle and one at a time with those it can hear.
fn limits() -> String {
    let repeaters = ATTACK.transmitter();
    let links = ATTACK.links();
    let sharing = (0..repeaters)
        .map(|node| {
            1 + links
                .iter()
                .filter(|&&(a, b)| (a == node && b < repeaters) || b == node)
                .count()
        })
        .max()
        .unwrap();
    // A message after two hops, with 2-byte path hashes.
    let ours = AppConfig::generated_defaults([1; 32])
        .radio()
        .packet_airtime_ms(45);
    let mut text = format!(
        "Theoretical limit in messages a minute, for a packet of 45 bytes that takes a ms: \
         duty cycle 0.10 * 60000 / a, channel 60000 / (k * a) with k = {sharing}, the most \
         repeaters that share the air around one of them.\n\n\
         | Firmware | a | Duty cycle | Channel |\n| --- | --- | --- | --- |\n"
    );
    for (name, airtime) in [("Official", airtime_ms(45)), ("This fork", ours)] {
        writeln!(
            text,
            "| {name} | {airtime} ms | {:.0} | {:.0} |",
            6_000.0 / f64::from(airtime),
            60_000.0 / (sharing as f64 * f64::from(airtime))
        )
        .unwrap();
    }
    text
}

/// Writes the tables to `MESH_AFTER`.
#[test]
#[ignore = "run by tools/compare-official.sh load"]
fn table() {
    let results = run(&(0..cases().len()).collect::<Vec<_>>());
    let mut rows = results.chunks(FIRMWARE.len());

    let mut text = format!(
        "Village, Dutch setup, {SEEDS} seeds: {} h of traffic, then {} h counted.\n\n{}\n",
        WARMUP_MS / 3_600_000,
        MEASURE_MS / 3_600_000,
        header("Real messages a minute")
    );
    let mut highest = [0; FIRMWARE.len()];
    for rate in RATES {
        let row = rows.next().unwrap();
        writeln!(text, "| {rate} |{}", columns(row)).unwrap();
        for (highest, runs) in highest.iter_mut().zip(row) {
            if mean(runs, |run| run.delivered).mean >= 95.0 {
                *highest = rate;
            }
        }
    }
    for ((name, _), highest) in FIRMWARE.iter().zip(highest) {
        writeln!(
            text,
            "\n{name}: at least 95% arrives up to {highest} messages a minute."
        )
        .unwrap();
    }
    writeln!(
        text,
        "\nWith {BUSY} real messages a minute and spam:\n\n{}",
        header("Spam, a minute")
    )
    .unwrap();
    for (_, name) in ATTACKS {
        for rate in ATTACK_RATES {
            writeln!(text, "| {name}, {rate} |{}", columns(rows.next().unwrap())).unwrap();
        }
    }
    let error = results
        .iter()
        .map(|runs| mean(runs, |run| run.delivered).error)
        .fold(0.0, f64::max);
    write!(
        text,
        "\nLargest standard error of a delivery: {error:.1} points.\n\n{}",
        limits()
    )
    .unwrap();
    std::fs::write(std::env::var("MESH_AFTER").unwrap(), text).unwrap();
}

/// Writes the chart and its table to the directory `MESH_AFTER`. With
/// `MESH_CHANGES`, also the changes from the table in `MESH_BEFORE` to there.
#[test]
#[ignore = "run by tools/compare-official.sh chart"]
fn write_chart() {
    let all = cases();
    let picked: Vec<_> = chart::CASES
        .iter()
        .flat_map(|&(real, attack, rate, _)| {
            all.iter()
                .enumerate()
                .filter_map(move |(index, (_, load))| {
                    let kind = (load.real_per_minute, load.attack, load.attack_per_minute);
                    (kind == (real, attack, rate)).then_some(index)
                })
        })
        .collect();
    let delivered: Vec<_> = run(&picked)
        .chunks(FIRMWARE.len())
        .map(|row| std::array::from_fn(|firmware| mean(&row[firmware], |run| run.delivered).mean))
        .collect();
    // Fails when a case of the chart is not in the list above.
    let delivered: chart::Delivered = delivered.try_into().unwrap();
    let pages = std::path::PathBuf::from(std::env::var("MESH_AFTER").unwrap());
    std::fs::write(pages.join("performance.svg"), chart::svg(&delivered)).unwrap();
    std::fs::write(pages.join("performance.md"), chart::markdown(&delivered)).unwrap();
    if let Ok(path) = std::env::var("MESH_CHANGES") {
        let base = std::env::var("MESH_BEFORE")
            .ok()
            .and_then(|path| std::fs::read_to_string(path).ok());
        std::fs::write(path, chart::changes(base.as_deref(), &delivered)).unwrap();
    }
}
