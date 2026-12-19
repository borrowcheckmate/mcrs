//! Limits how often adverts are repeated. Every remembered node may have a few
//! repeated and then one an hour. Keys are free to make, so nodes that aren't
//! remembered share one limit. A remembered node's advert also has to be newer
//! than its last, so that old adverts can't use up its allowance.

use alloc::vec::Vec;
use terp_protocol::PUB_KEY_SIZE;

const NODES: usize = 512;
/// No timer of a repeater floods adverts more often than this refills.
const NODE_BURST: u32 = 3;
const NODE_INTERVAL_S: u32 = 3600;
/// 360 an hour, above the 250 of 3000 nodes that advertise every 12 hours. The
/// burst is for the many who press "advert" at once.
const NEW_BURST: u32 = 240;
const NEW_INTERVAL_S: u32 = 10;
/// How long after its allowance is full again a node may go back in time, as
/// one does whose clock was wrong or has reset.
const FORGET_S: u32 = 24 * 3600;
/// Enough to outlast the copies of one advert, which arrive within seconds.
const REFUSED_REMEMBERED: usize = 32;

/// Adverts refused since startup, by why. Each counts once, however many
/// copies of it are heard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Refused {
    /// Its node is over its own limit.
    pub node_limit: u32,
    /// Not newer than the last one of its node.
    pub not_newer: u32,
    /// The limit that nodes which aren't remembered share is used up.
    pub new_limit: u32,
}

struct Node {
    /// The start of the public key. Too long to make another key that matches.
    key: [u8; 8],
    timestamp: u32,
    full_at_s: u32,
}

pub(crate) struct AdvertLimiter {
    nodes: Vec<Node>,
    new_full_at_s: u32,
    refused: Refused,
    /// The last refused adverts, by node and timestamp.
    recent: [Option<([u8; 8], u32)>; REFUSED_REMEMBERED],
    next_recent: usize,
}

/// Whether a bucket, kept as the time at which it is full again, has one left.
fn has_one(full_at_s: &mut u32, now_s: u32, burst: u32, interval_s: u32) -> bool {
    let size_s = burst * interval_s;
    // Capped, so that a clock that goes back doesn't lengthen the wait.
    *full_at_s = (*full_at_s).min(now_s.saturating_add(size_s));
    full_at_s.saturating_sub(now_s) + interval_s <= size_s
}

fn take_one(full_at_s: &mut u32, now_s: u32, interval_s: u32) {
    *full_at_s = (*full_at_s).max(now_s).saturating_add(interval_s);
}

fn seconds(now_ms: u64) -> u32 {
    u32::try_from(now_ms / 1000).unwrap_or(u32::MAX)
}

fn short_key(public_key: &[u8; PUB_KEY_SIZE]) -> [u8; 8] {
    let mut key = [0; 8];
    key.copy_from_slice(&public_key[..8]);
    key
}

impl AdvertLimiter {
    pub fn new() -> Self {
        Self {
            nodes: Vec::with_capacity(NODES),
            new_full_at_s: 0,
            refused: Refused::default(),
            recent: [None; REFUSED_REMEMBERED],
            next_recent: 0,
        }
    }

    /// Whether to repeat an advert. Takes nothing from an allowance, so it can
    /// be asked before the slow signature check.
    pub fn allows(&mut self, public_key: &[u8; PUB_KEY_SIZE], timestamp: u32, now_ms: u64) -> bool {
        let now_s = seconds(now_ms);
        let key = short_key(public_key);
        let refusal = match self.nodes.iter_mut().find(|node| node.key == key) {
            Some(node) => {
                let has_one = has_one(&mut node.full_at_s, now_s, NODE_BURST, NODE_INTERVAL_S);
                if timestamp <= node.timestamp && now_s < node.full_at_s.saturating_add(FORGET_S) {
                    Some(&mut self.refused.not_newer)
                } else {
                    (!has_one).then_some(&mut self.refused.node_limit)
                }
            }
            None => (!has_one(&mut self.new_full_at_s, now_s, NEW_BURST, NEW_INTERVAL_S))
                .then_some(&mut self.refused.new_limit),
        };
        let Some(counter) = refusal else {
            return true;
        };
        if !self.recent.contains(&Some((key, timestamp))) {
            *counter = counter.saturating_add(1);
            self.recent[self.next_recent] = Some((key, timestamp));
            self.next_recent = (self.next_recent + 1) % REFUSED_REMEMBERED;
        }
        false
    }

    /// What `allows` would answer, without changing or counting anything.
    pub fn would_allow(
        &self,
        public_key: &[u8; PUB_KEY_SIZE],
        timestamp: u32,
        now_ms: u64,
    ) -> bool {
        let now_s = seconds(now_ms);
        let key = short_key(public_key);
        match self.nodes.iter().find(|node| node.key == key) {
            Some(node) => {
                let mut full_at_s = node.full_at_s;
                let has_one = has_one(&mut full_at_s, now_s, NODE_BURST, NODE_INTERVAL_S);
                has_one
                    && !(timestamp <= node.timestamp && now_s < full_at_s.saturating_add(FORGET_S))
            }
            None => has_one(
                &mut self.new_full_at_s.clone(),
                now_s,
                NEW_BURST,
                NEW_INTERVAL_S,
            ),
        }
    }

    pub fn refused(&self) -> Refused {
        self.refused
    }

    /// Counts an advert that `allows` let through, once its signature is verified.
    pub fn record(&mut self, public_key: &[u8; PUB_KEY_SIZE], timestamp: u32, now_ms: u64) {
        let now_s = seconds(now_ms);
        let key = short_key(public_key);
        if let Some(node) = self.nodes.iter_mut().find(|node| node.key == key) {
            take_one(&mut node.full_at_s, now_s, NODE_INTERVAL_S);
            node.timestamp = timestamp;
            return;
        }
        take_one(&mut self.new_full_at_s, now_s, NEW_INTERVAL_S);
        let node = Node {
            key,
            timestamp,
            full_at_s: now_s.saturating_add(NODE_INTERVAL_S),
        };
        if self.nodes.len() < NODES {
            self.nodes.push(node);
        // Forget the node that is closest to a full bucket, which loses least.
        } else if let Some(oldest) = self.nodes.iter_mut().min_by_key(|node| node.full_at_s) {
            *oldest = node;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering};

    const HOUR_MS: u64 = 3_600_000;

    fn key(node: u32) -> [u8; PUB_KEY_SIZE] {
        let mut key = [0; PUB_KEY_SIZE];
        key[..4].copy_from_slice(&node.to_le_bytes());
        key
    }

    fn advert(limiter: &mut AdvertLimiter, node: u32, timestamp: u32, now_ms: u64) -> bool {
        let would = limiter.would_allow(&key(node), timestamp, now_ms);
        let allowed = limiter.allows(&key(node), timestamp, now_ms);
        assert_eq!(would, allowed, "would_allow disagrees");
        if allowed {
            limiter.record(&key(node), timestamp, now_ms);
        }
        allowed
    }

    /// How many of `times` adverts, each newer than any before, are repeated.
    fn allowed(limiter: &mut AdvertLimiter, node: u32, times: u32, now_ms: u64) -> usize {
        static TIMESTAMP: AtomicU32 = AtomicU32::new(1);
        (0..times)
            .filter(|_| {
                let timestamp = TIMESTAMP.fetch_add(1, Ordering::Relaxed);
                advert(limiter, node, timestamp, now_ms)
            })
            .count()
    }

    #[test]
    fn each_reason_is_counted_once_per_advert() {
        let mut limiter = AdvertLimiter::new();
        for timestamp in [10, 11, 12] {
            assert!(advert(&mut limiter, 0, timestamp, 0));
        }
        // Two copies each. An old one is old, even from a node over its limit.
        for timestamp in [13, 13, 5, 5] {
            assert!(!advert(&mut limiter, 0, timestamp, 0));
        }
        for node in 1..NEW_BURST {
            assert!(advert(&mut limiter, node, 1, 0));
        }
        for node in [1000, 1000, 1001] {
            assert!(!advert(&mut limiter, node, 1, 0));
        }
        let expected = Refused {
            node_limit: 1,
            not_newer: 1,
            new_limit: 2,
        };
        assert_eq!(limiter.refused(), expected);

        limiter.refused.not_newer = u32::MAX;
        assert!(!advert(&mut limiter, 0, 6, 0));
        assert_eq!(limiter.refused().not_newer, u32::MAX);
    }

    #[test]
    fn a_node_gets_a_burst_and_then_one_an_hour() {
        let mut limiter = AdvertLimiter::new();
        assert_eq!(allowed(&mut limiter, 1, 10, 0), 3);
        assert_eq!(allowed(&mut limiter, 1, 10, HOUR_MS - 1000), 0);
        assert_eq!(allowed(&mut limiter, 1, 10, HOUR_MS), 1);
        assert_eq!(allowed(&mut limiter, 1, 10, 10 * HOUR_MS), 3);
        assert_eq!(allowed(&mut limiter, 2, 10, 10 * HOUR_MS), 3);
    }

    #[test]
    fn new_nodes_share_a_limit_that_remembered_nodes_dont() {
        let mut limiter = AdvertLimiter::new();
        assert_eq!(allowed(&mut limiter, 0, 1, 0), 1);
        for node in 1..NEW_BURST {
            assert!(advert(&mut limiter, node, 1, 0), "node {node}");
        }
        assert!(!advert(&mut limiter, 1000, 1, 0));
        assert!(advert(&mut limiter, 0, u32::MAX, 0));
        assert!(advert(&mut limiter, 1000, 1, 10_000));
        assert!(!advert(&mut limiter, 1001, 1, 10_000));
    }

    #[test]
    fn a_full_table_forgets_an_idle_node_before_a_limited_one() {
        let mut limiter = AdvertLimiter::new();
        assert_eq!(allowed(&mut limiter, 0, 10, 0), 3);
        // As fast as new nodes are let in, until the table has turned over.
        for node in 1..=NODES as u32 + 100 {
            assert!(advert(&mut limiter, node, 1, u64::from(node) * 10_000));
            if node == 200 {
                assert_eq!(allowed(&mut limiter, 0, 10, 2_000_000), 0);
            }
        }
        assert_eq!(limiter.nodes.len(), NODES);
        assert_eq!(limiter.nodes.capacity(), NODES);
        assert_eq!(size_of::<Node>(), 16);
    }

    #[test]
    fn a_clock_that_jumps_doesnt_block_for_longer() {
        let mut limiter = AdvertLimiter::new();
        assert_eq!(allowed(&mut limiter, 1, 10, 100 * HOUR_MS), 3);
        assert_eq!(allowed(&mut limiter, 1, 10, 0), 0);
        assert_eq!(allowed(&mut limiter, 1, 10, HOUR_MS), 1);
        // The shared limit waits one interval, not a hundred hours.
        assert_eq!(allowed(&mut limiter, 2, 1, 0), 0);
        assert_eq!(allowed(&mut limiter, 2, 10, 10_000), 3);
    }

    #[test]
    fn an_advert_that_is_not_newer_is_not_repeated_or_counted() {
        let mut limiter = AdvertLimiter::new();
        assert!(advert(&mut limiter, 1, 100, 0));
        for timestamp in [100, 99, 0] {
            assert!(!advert(&mut limiter, 1, timestamp, 1000));
        }
        assert!(advert(&mut limiter, 1, 101, 1000));
        assert!(advert(&mut limiter, 1, 102, 1000));
    }

    #[test]
    fn a_node_may_go_back_in_time_after_a_day_of_silence() {
        let mut limiter = AdvertLimiter::new();
        assert!(advert(&mut limiter, 1, u32::MAX, 0));
        // Its allowance is full again after an hour. Refused adverts don't add to that.
        assert!(!advert(&mut limiter, 1, 100, 25 * HOUR_MS - 1000));
        assert!(advert(&mut limiter, 1, 100, 25 * HOUR_MS));
        assert!(!advert(&mut limiter, 1, 100, 25 * HOUR_MS));
        assert!(advert(&mut limiter, 1, 101, 25 * HOUR_MS));
    }
}
