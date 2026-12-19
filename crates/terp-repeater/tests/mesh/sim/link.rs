//! Whether a packet on a weak link can be decoded: its signal-to-noise ratio
//! against what the chip needs, with fading that differs per packet.
//!
//! What is published:
//! - The lowest SNR at which the SX1261/2 demodulates: −7.5 dB at SF7, 2.5 dB
//!   less for each step up (SX1261/2 datasheet, rev. 2.1, table 6-1 "Spreading
//!   factor", the same figures as Semtech AN1200.22 "LoRa modulation basics").
//! - Coding rates 4/5 and 4/6 only detect errors, 4/7 and 4/8 correct one bit
//!   per codeword (Afisiadis, Burg, Balatsoukas-Stimming, "Coded LoRa frame
//!   error rate analysis", IEEE ICC 2020). No gain in dB that we could source,
//!   so the coding rate does not change the threshold here.
//!
//! What is assumed, and can be changed here:
//! - How SNR falls with distance, `PATH_LOSS_EXPONENT`, and how far apart two
//!   radios can still be linked, `EDGE`.
//! - Fading: a normal spread of `FADING_DB` per packet and receiver.
//! - A short preamble costs `PREAMBLE_DB` per halving below 32 symbols. Nothing
//!   published ties the preamble to reception: this follows MeshCore's field
//!   tests, which went from 16 to 32 symbols (its PR 1954). Set
//!   `MESH_PREAMBLE_DB=0` to switch it off.
use std::sync::OnceLock;

/// Links reach this far, as a multiple of a scene's range, where they are at
/// the limit of SF7. Those beyond the range are the weak ones, at the edge.
pub const EDGE: f64 = 1.38;
/// Between free space (2) and a built-up area (4), for antennas on roofs.
const PATH_LOSS_EXPONENT: f64 = 3.0;
const FADING_DB: f64 = 3.0;
const PREAMBLE_DB: f64 = 1.5;
/// Every node in the simulation sends at SF7.
const SPREADING_FACTOR: u8 = 7;

/// The lowest SNR at which the chip still demodulates.
pub fn demodulation_limit_db(spreading_factor: u8) -> f64 {
    -2.5 * (f64::from(spreading_factor) - 4.0)
}

/// The average SNR of a link at `distance`.
pub fn snr_db(distance: f64, range: f64) -> f64 {
    demodulation_limit_db(SPREADING_FACTOR)
        + 10.0 * PATH_LOSS_EXPONENT * (EDGE * range / distance).log10()
}

/// The extra SNR that a preamble shorter than 32 symbols needs to be detected.
pub fn preamble_cost_db(preamble: u16) -> f64 {
    static PER_HALVING: OnceLock<f64> = OnceLock::new();
    let per_halving = PER_HALVING.get_or_init(|| {
        std::env::var("MESH_PREAMBLE_DB")
            .map_or(PREAMBLE_DB, |value| value.parse().expect("MESH_PREAMBLE_DB"))
    });
    per_halving * (32.0 / f64::from(preamble)).log2().max(0.0)
}

/// Whether `node` decodes transmission `index`, sent over a link with an average
/// of `snr`. The same arguments always give the same answer.
pub fn decodes(snr: f64, preamble: u16, seed: u32, node: usize, index: usize) -> bool {
    snr + fading_db(seed, node, index)
        >= demodulation_limit_db(SPREADING_FACTOR) + preamble_cost_db(preamble)
}

/// A normal sample from a hash of the packet and its receiver (Box–Muller).
fn fading_db(seed: u32, node: usize, index: usize) -> f64 {
    let mut state = u64::from(seed) << 40 ^ (node as u64) << 32 ^ index as u64;
    let mut uniform = || {
        // splitmix64
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
    };
    let (a, b) = (uniform().max(f64::MIN_POSITIVE), uniform());
    FADING_DB * (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}

#[test]
fn decoding_follows_the_margin_and_the_preamble() {
    let share = |margin: f64, preamble| {
        let snr = demodulation_limit_db(7) + margin;
        (0..20_000)
            .filter(|&index| decodes(snr, preamble, 1, 3, index))
            .count() as f64
            / 20_000.0
    };
    assert!((share(0.0, 32) - 0.5).abs() < 0.02);
    // One and two standard deviations.
    assert!((share(3.0, 32) - 0.841).abs() < 0.02);
    assert!((share(6.0, 32) - 0.977).abs() < 0.01);
    assert!(share(0.0, 16) < 0.35);
    assert_eq!(share(1.0, 64), share(1.0, 32));
    assert_eq!(demodulation_limit_db(7), -7.5);
    assert_eq!(demodulation_limit_db(12), -20.0);
    assert!((snr_db(EDGE * 3.1, 3.1) + 7.5).abs() < 1e-9);
    assert!((snr_db(EDGE * 3.1 / 2.0, 3.1) - 1.53).abs() < 0.01);
}
