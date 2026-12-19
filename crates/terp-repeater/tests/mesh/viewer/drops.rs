//! Why a repeater kept quiet about a packet it heard, as the viewer shows it.
//! Neither firmware says so on the host, so it follows from what each node did,
//! the same way for both.
use std::collections::{BTreeMap, BTreeSet};

/// Why a repeater didn't pass on a flood it decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reason {
    /// It had heard or sent the same payload before.
    Duplicate,
    /// Spam that this firmware's protection in the scene refused.
    Protection,
    /// Anything else: a full queue, a limit, or a filter the scene isn't about.
    NotRepeated,
}

/// One transmission, as far as the reasons go.
#[derive(Clone)]
pub struct Heard<'a> {
    pub from: usize,
    pub payload: &'a [u8],
    pub flood: bool,
}

/// For every transmission, the one that started its wave: the last one with the
/// same payload from a radio that isn't a repeater, or else the first one with it.
pub fn waves(sent: &[Heard], repeaters: usize) -> Vec<usize> {
    let mut last = BTreeMap::new();
    sent.iter()
        .enumerate()
        .map(|(index, packet)| {
            if packet.from >= repeaters {
                last.insert(packet.payload, index);
            }
            *last.entry(packet.payload).or_insert(index)
        })
        .collect()
}

/// The reasons why each repeater didn't pass on a flood it decoded, by
/// transmission. `spam` says which waves the attacker started, and `protected`
/// whether the firmware has a protection against them in this scene.
pub fn reasons(
    sent: &[Heard],
    waves: &[usize],
    repeaters: usize,
    received: impl Fn(usize, usize) -> bool,
    spam: impl Fn(usize) -> bool,
    protected: bool,
) -> Vec<Vec<(usize, Reason)>> {
    let mut reasons = vec![Vec::new(); sent.len()];
    for node in 0..repeaters {
        let repeated: BTreeSet<_> = (0..sent.len())
            .filter(|&index| sent[index].from == node)
            .map(|index| waves[index])
            .collect();
        let mut heard = BTreeSet::new();
        let mut reached = BTreeSet::new();
        for (index, packet) in sent.iter().enumerate() {
            if packet.from == node {
                heard.insert(packet.payload);
                continue;
            }
            if !packet.flood || !received(node, index) {
                continue;
            }
            let wave = waves[index];
            let first = reached.insert(wave);
            let reason = if first && repeated.contains(&wave) {
                None
            } else if heard.contains(packet.payload) {
                Some(Reason::Duplicate)
            } else if protected && spam(wave) {
                Some(Reason::Protection)
            } else {
                Some(Reason::NotRepeated)
            };
            heard.insert(packet.payload);
            reasons[index].extend(reason.map(|reason| (node, reason)));
        }
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(from: usize, payload: &[u8]) -> Heard<'_> {
        Heard {
            from,
            payload,
            flood: true,
        }
    }

    /// Two repeaters 0 and 1 that hear each other, a phone 2 and an attacker 3
    /// that both reach repeater 0 only.
    fn run(sent: &[Heard], protected: bool) -> Vec<Vec<(usize, Reason)>> {
        let waves = waves(sent, 2);
        let received = |node: usize, index: usize| match sent[index].from {
            0 => node == 1,
            1 => node == 0,
            _ => node == 0,
        };
        reasons(
            sent,
            &waves,
            2,
            received,
            |wave| sent[wave].from == 3,
            protected,
        )
    }

    #[test]
    fn a_repeated_message_is_no_drop_and_its_echo_a_duplicate() {
        let sent = [heard(2, b"a"), heard(0, b"a"), heard(1, b"a")];
        assert_eq!(
            run(&sent, true),
            [vec![], vec![], vec![(0, Reason::Duplicate)]]
        );
    }

    #[test]
    fn spam_that_is_not_repeated_is_stopped_only_by_a_protection() {
        let sent = [heard(3, b"s")];
        assert_eq!(run(&sent, true), [vec![(0, Reason::Protection)]]);
        assert_eq!(run(&sent, false), [vec![(0, Reason::NotRepeated)]]);
        assert_eq!(
            run(&[heard(2, b"m")], true),
            [vec![(0, Reason::NotRepeated)]]
        );
    }

    #[test]
    fn a_replay_is_a_new_wave_that_is_refused_if_remembered() {
        let first = [heard(2, b"a"), heard(0, b"a")];
        let remembered = [&first[..], &[heard(3, b"a")]].concat();
        assert_eq!(waves(&remembered, 2), [0, 0, 2]);
        assert_eq!(run(&remembered, true)[2], [(0, Reason::Duplicate)]);
        let forgotten = [&first[..], &[heard(3, b"a"), heard(0, b"a")]].concat();
        assert_eq!(run(&forgotten, true)[2], []);
    }

    #[test]
    fn what_is_not_flooded_has_no_reason() {
        let sent = [Heard {
            flood: false,
            ..heard(3, b"d")
        }];
        assert_eq!(run(&sent, true), [vec![]]);
    }
}
