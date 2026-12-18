//! Limits how many flooded direct messages (TXT_MSG) a repeater passes on, as
//! `filter rate 02` in the Dutch MeshCore firmware. A phone floods a direct
//! message only while it has no route to the receiver, so honest ones are rare,
//! and a repeater can't read them to tell them apart. All senders share the limit.

use alloc::{format, string::String};

/// The longest window, a day.
pub const MAX_SECONDS: u32 = 86_400;

/// At most `limit` messages in `seconds`; a limit of 0 is no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectRate {
    pub limit: u16,
    pub seconds: u32,
}

impl DirectRate {
    /// `<type> <limit> <seconds>`, as the command takes it. Only type 02.
    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_ascii_whitespace();
        let (kind, limit, seconds) = (words.next()?, words.next()?, words.next()?);
        if words.next().is_some() || !matches!(kind, "2" | "02") {
            return None;
        }
        Some(Self {
            limit: limit.parse().ok()?,
            seconds: seconds
                .parse()
                .ok()
                .filter(|seconds| (1..=MAX_SECONDS).contains(seconds))?,
        })
    }

    pub fn text(&self) -> String {
        format!("02 {} {}", self.limit, self.seconds)
    }
}

/// The limits of `filter rate 02 auto`, as Dutch MeshCore advises for a typical
/// repeater and for a busy or abused one.
pub const QUIET: DirectRate = DirectRate {
    limit: 20,
    seconds: 60,
};
pub const BUSY: DirectRate = DirectRate {
    limit: 5,
    seconds: 60,
};

/// `filter rate 02`: the limit an owner chose, or one that follows how busy the
/// repeater is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectLimit {
    Auto,
    Fixed(DirectRate),
}

impl DirectLimit {
    /// `auto`, or `<type> <limit> <seconds>` as `DirectRate::parse` takes it.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "02 auto" | "2 auto" | "auto" => Some(Self::Auto),
            text => DirectRate::parse(text).map(Self::Fixed),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Auto => String::from("02 auto"),
            Self::Fixed(rate) => rate.text(),
        }
    }

    /// The rate that applies now.
    pub fn rate(&self, busy: bool) -> DirectRate {
        match self {
            Self::Auto if busy => BUSY,
            Self::Auto => QUIET,
            Self::Fixed(rate) => *rate,
        }
    }
}

/// A generic cell rate algorithm: a burst of `limit`, then one message every
/// `seconds / limit`. It keeps one time, so its memory never grows.
#[derive(Clone, Debug, Default)]
pub struct DirectLimiter {
    /// When the allowance is full again.
    full_at_ms: u64,
}

impl DirectLimiter {
    /// Whether a new message may pass, and if so, takes it from the allowance.
    pub fn allows(&mut self, rate: DirectRate, now_ms: u64) -> bool {
        if rate.limit == 0 {
            return true;
        }
        let window_ms = u64::from(rate.seconds) * 1000;
        let full_at_ms = self
            .full_at_ms
            .max(now_ms)
            .saturating_add(window_ms / u64::from(rate.limit));
        if full_at_ms - now_ms > window_ms {
            return false;
        }
        self.full_at_ms = full_at_ms;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const FIVE_A_MINUTE: DirectRate = DirectRate {
        limit: 5,
        seconds: 60,
    };

    fn passed(limiter: &mut DirectLimiter, rate: DirectRate, times_ms: &[u64]) -> usize {
        times_ms
            .iter()
            .filter(|now| limiter.allows(rate, **now))
            .count()
    }

    #[test]
    fn allows_a_burst_then_the_rate() {
        let mut limiter = DirectLimiter::default();
        let start = 1_000_000;
        assert_eq!(passed(&mut limiter, FIVE_A_MINUTE, &[start; 8]), 5);
        // One comes back every 12 seconds.
        assert!(!limiter.allows(FIVE_A_MINUTE, start + 11_999));
        assert!(limiter.allows(FIVE_A_MINUTE, start + 12_000));
        assert!(!limiter.allows(FIVE_A_MINUTE, start + 12_000));
        // A steady flood gets 5 a minute through, however fast it is:
        let flood: Vec<u64> = (0..6_000).map(|i| start + 100_000 + i * 100).collect();
        // The burst, then one at 12 s, 24 s, ... up to 588 s.
        assert_eq!(passed(&mut limiter, FIVE_A_MINUTE, &flood), 5 + 49);
        // After a quiet minute, the whole burst again.
        assert_eq!(
            passed(&mut limiter, FIVE_A_MINUTE, &[start + 800_000; 8]),
            5
        );
    }

    #[test]
    fn a_limit_of_zero_is_none() {
        let mut limiter = DirectLimiter::default();
        let off = DirectRate {
            limit: 0,
            seconds: 60,
        };
        assert_eq!(passed(&mut limiter, off, &[0; 1000]), 1000);
        // More than a thousand a second costs nothing each, and never overflows.
        let many = DirectRate {
            limit: u16::MAX,
            seconds: 1,
        };
        assert_eq!(passed(&mut limiter, many, &[u64::MAX - 5_000; 100]), 100);
        let day = DirectRate {
            limit: 1,
            seconds: MAX_SECONDS,
        };
        assert_eq!(
            passed(&mut DirectLimiter::default(), day, &[u64::MAX / 2; 3]),
            1
        );
    }

    #[test]
    fn parses_the_command_of_dutch_meshcore() {
        assert_eq!(DirectRate::parse("02 5 60"), Some(FIVE_A_MINUTE));
        assert_eq!(DirectRate::parse("2 5 60"), Some(FIVE_A_MINUTE));
        assert_eq!(
            DirectRate::parse("02 0 1"),
            Some(DirectRate {
                limit: 0,
                seconds: 1
            })
        );
        assert_eq!(FIVE_A_MINUTE.text(), "02 5 60");
        assert_eq!(DirectLimit::parse("02 auto"), Some(DirectLimit::Auto));
        assert_eq!(DirectLimit::parse("auto"), Some(DirectLimit::Auto));
        assert_eq!(DirectLimit::Auto.text(), "02 auto");
        assert_eq!(DirectLimit::Auto.rate(false), QUIET);
        assert_eq!(DirectLimit::Auto.rate(true), BUSY);
        let fixed = DirectLimit::parse("02 5 60").unwrap();
        assert_eq!(fixed, DirectLimit::Fixed(FIVE_A_MINUTE));
        assert_eq!(
            (fixed.rate(false), fixed.text()),
            (FIVE_A_MINUTE, "02 5 60".into())
        );
        assert_eq!(DirectLimit::parse("05 auto"), None);
        for bad in [
            "",
            "02",
            "02 5",
            "05 5 60",
            "02 -1 60",
            "02 65536 60",
            "02 5 0",
            "02 5 86401",
            "02 5 60 3",
            "02 x 60",
        ] {
            assert_eq!(DirectRate::parse(bad), None, "{bad}");
        }
    }
}
