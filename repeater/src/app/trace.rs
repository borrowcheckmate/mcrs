//! `trace on`: a console line for each received packet, with what the repeater
//! did with it. Lines go to the console's log queue without waiting, so tracing
//! never holds up the radio; those that don't fit are counted, and the count is
//! said before the next line that fits.

use super::{AppContext, RxEvent, radio_metrics::SnrDb};
use crate::platform::{CONSOLE_LOG, CONSOLE_LOG_PREFIX, Platform, Storage};
use alloc::{format, string::String};
use core::{cell::Cell, fmt};
use mcrs_protocol::Packet;

/// What the repeater did with a packet, or would do with one for `test rx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Queued, to be sent after the delay.
    Forward {
        delay_ms: u32,
    },
    Duplicate,
    QueueFull,
    /// The reason the forwarding rules log. Those of the spam filters are also
    /// counted in `stats-filter` and `stats-adverts`.
    Drop(&'static str),
    /// Not one this repeater should repeat, such as one past the hop limit.
    NotForwarded(&'static str),
    ForThisNode,
}

impl Verdict {
    pub(crate) fn forward_unless_seen<P: Platform, S: Storage>(
        context: &AppContext<P, S>,
        signature: [u8; 8],
        delay_ms: u32,
    ) -> Self {
        if context.is_seen_or_pending(signature) {
            Self::Duplicate
        } else {
            Self::Forward { delay_ms }
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forward { delay_ms } => write!(f, "forward in {delay_ms} ms"),
            Self::Duplicate => f.write_str("drop: duplicate"),
            Self::QueueFull => f.write_str("drop: outbound queue full"),
            Self::Drop(reason) => write!(f, "drop: {reason}"),
            Self::NotForwarded(reason) => write!(f, "not forwarded: {reason}"),
            Self::ForThisNode => f.write_str("for this node"),
        }
    }
}

/// The route, payload and start of the hash of a packet, as `trace` and
/// `test rx` show it.
pub(crate) fn describe(packet: &Packet) -> String {
    let mut text = format!("{:?}/{:?} ", packet.route_type, packet.payload.kind());
    match packet.dedup_signature() {
        Ok(signature) => signature[..4]
            .iter()
            .for_each(|byte| text.push_str(&format!("{byte:02x}"))),
        Err(_) => text.push_str("--------"),
    }
    text
}

fn heard_at(event: &RxEvent) -> String {
    format!(
        "{}.{:03} rssi {} snr {}",
        event.received_at_ms / 1000,
        event.received_at_ms % 1000,
        event.rssi,
        SnrDb(event.snr_quarters)
    )
}

/// Whether tracing is on, and how many lines didn't fit. Off at every start.
#[derive(Default)]
pub(crate) struct Trace {
    on: Cell<bool>,
    skipped: Cell<u32>,
}

impl Trace {
    pub(crate) fn set(&self, on: bool) {
        self.on.set(on);
        self.skipped.set(0);
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on.get()
    }

    /// The start of the packet's line, only while tracing.
    pub(super) fn heard(&self, packet: &Packet, event: &RxEvent) -> Option<String> {
        self.on
            .get()
            .then(|| format!("{} {}", heard_at(event), describe(packet)))
    }

    pub(super) fn decided(&self, heard: Option<String>, verdict: Verdict) {
        if let Some(heard) = heard {
            self.emit(format!("{heard}: {verdict}"), console_send);
        }
    }

    pub(super) fn undecodable(&self, event: &RxEvent, error: mcrs_protocol::Error) {
        if self.on.get() {
            let line = format!(
                "{} {} bytes: drop: does not decode ({error})",
                heard_at(event),
                event.payload.len()
            );
            self.emit(line, console_send);
        }
    }

    fn emit(&self, line: String, mut send: impl FnMut(String) -> bool) {
        let skipped = self.skipped.get();
        if skipped > 0 {
            if !send(format!(
                "{CONSOLE_LOG_PREFIX}trace: {skipped} lines skipped\r\n"
            )) {
                self.skipped.set(skipped.saturating_add(1));
                return;
            }
            self.skipped.set(0);
        }
        if !send(format!("{CONSOLE_LOG_PREFIX}trace {line}\r\n")) {
            self.skipped.set(self.skipped.get().saturating_add(1));
        }
    }
}

fn console_send(line: String) -> bool {
    CONSOLE_LOG.try_send(line).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn lines_that_dont_fit_are_counted_and_said_later() {
        let trace = Trace::default();
        trace.set(true);
        let mut sent = Vec::new();
        let mut fits = [true, false, false, true, true].into_iter();
        for line in ["a", "b", "c", "d"] {
            trace.emit(String::from(line), |line| {
                let fits = fits.next().unwrap();
                if fits {
                    sent.push(line);
                }
                fits
            });
        }
        assert_eq!(
            sent,
            [
                "| trace a\r\n",
                "| trace: 2 lines skipped\r\n",
                "| trace d\r\n"
            ]
        );
        assert_eq!(trace.skipped.get(), 0);
    }

    #[test]
    fn off_formats_nothing() {
        let sender = super::super::config::AppConfig::generated_defaults([2; 32]);
        let bytes = super::super::discovery::flood_advert(&sender, 10).unwrap();
        let packet = Packet::decode(&bytes).unwrap();
        let event = RxEvent {
            payload: bytes,
            rssi: -90,
            snr_quarters: 29,
            received_at_ms: 12_345,
        };
        let trace = Trace::default();
        assert!(trace.heard(&packet, &event).is_none());
        trace.set(true);
        let line = trace.heard(&packet, &event).unwrap();
        assert!(
            line.starts_with("12.345 rssi -90 snr 7.25 Flood/Advert "),
            "{line}"
        );
        assert_eq!(
            line.len(),
            "12.345 rssi -90 snr 7.25 Flood/Advert ".len() + 8
        );
    }

    #[test]
    fn verdicts_read_as_the_drop_reasons() {
        assert_eq!(
            alloc::format!("{}", Verdict::Forward { delay_ms: 812 }),
            "forward in 812 ms"
        );
        assert_eq!(
            alloc::format!("{}", Verdict::Drop("old or too frequent advert")),
            "drop: old or too frequent advert"
        );
        assert_eq!(
            alloc::format!("{}", Verdict::NotForwarded("advert hop limit")),
            "not forwarded: advert hop limit"
        );
    }
}
