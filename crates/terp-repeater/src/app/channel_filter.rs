//! Checks flooded group texts on channels whose key anyone can know: Public, and
//! the hashtag channels on the watch list, whose key is derived from the name as
//! the MeshCore apps do. As the Dutch MeshCore packet filter, a message is only
//! judged when its MAC checks out under one of those keys: about one private
//! channel in 256 shares a hash byte with Public, and its messages must pass.

use super::crypto::open_group;
use alloc::{string::String, vec::Vec};
use terp_protocol::GroupEncryptedPayload;
use sha2::{Digest, Sha256};

/// The Public channel's key, as in the official firmware and apps.
const PUBLIC_KEY: [u8; 16] = [
    0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
];
pub const MAX_WATCHED: usize = 4;
const MAX_NAME_LEN: usize = 31;
/// One week, the longest `filter age`.
pub const MAX_AGE_MINUTES: u16 = 10_080;
/// 2026-01-01. A clock before it has not been set: unset, it counts from zero.
const CLOCK_SET_AFTER: u32 = 1_767_225_600;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Channel {
    name: String,
    key: [u8; 32],
    hash: u8,
}

impl Channel {
    fn new(name: &str, key: [u8; 16]) -> Self {
        let mut padded = [0; 32];
        padded[..16].copy_from_slice(&key);
        Self {
            name: String::from(name),
            key: padded,
            hash: Sha256::digest(key)[0],
        }
    }

    fn hashtag(name: &str) -> Self {
        let digest = Sha256::digest(name.as_bytes());
        Self::new(name, digest[..16].try_into().unwrap())
    }
}

/// The settings of the check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelFilter {
    /// Drop messages whose text is empty, invalid UTF-8, or whose time is zero.
    pub malformed: bool,
    /// Drop messages more than this many minutes off the repeater's clock; 0 is off.
    pub age_minutes: u16,
    watched: Vec<Channel>,
}

/// Why a message was not passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Malformed,
    Old,
    /// Over `filter rate`, of flooded direct messages.
    Rate,
}

/// Messages refused since startup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub malformed: u32,
    pub old: u32,
    pub rate: u32,
}

impl Refused {
    pub fn count(&mut self, refusal: Refusal) {
        let counter = match refusal {
            Refusal::Malformed => &mut self.malformed,
            Refusal::Old => &mut self.old,
            Refusal::Rate => &mut self.rate,
        };
        *counter = counter.saturating_add(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchError {
    /// Not `#` and 1 to 30 characters without spaces or commas.
    Name,
    Full,
}

impl ChannelFilter {
    pub const fn new(malformed: bool, age_minutes: u16) -> Self {
        Self {
            malformed,
            age_minutes,
            watched: Vec::new(),
        }
    }

    /// Adds a hashtag channel, or does nothing if it is watched already.
    pub fn watch(&mut self, name: &str) -> Result<(), WatchError> {
        let valid = name.len() <= MAX_NAME_LEN
            && name.strip_prefix('#').is_some_and(|rest| {
                !rest.is_empty() && !rest.contains(|c: char| c == ',' || c.is_whitespace())
            });
        if !valid {
            return Err(WatchError::Name);
        }
        if self.watched.iter().any(|channel| channel.name == name) {
            return Ok(());
        }
        if self.watched.len() >= MAX_WATCHED {
            return Err(WatchError::Full);
        }
        self.watched.push(Channel::hashtag(name));
        Ok(())
    }

    /// Removes a hashtag channel, and returns whether it was watched.
    pub fn unwatch(&mut self, name: &str) -> bool {
        let before = self.watched.len();
        self.watched.retain(|channel| channel.name != name);
        self.watched.len() != before
    }

    /// The watched channels, separated by commas, as stored.
    pub fn watch_list(&self) -> String {
        let names: Vec<&str> = self.watched.iter().map(|c| c.name.as_str()).collect();
        names.join(",")
    }

    /// Replaces the watch list with a stored one.
    pub fn set_watch_list(&mut self, list: &str) -> Result<(), WatchError> {
        let mut next = Self::new(self.malformed, self.age_minutes);
        for name in list.split(',').filter(|name| !name.is_empty()) {
            next.watch(name)?;
        }
        self.watched = next.watched;
        Ok(())
    }

    /// Whether a flooded group text must not be passed on. `now_s` is the
    /// repeater's clock.
    pub fn check(&self, payload: &GroupEncryptedPayload, now_s: u32) -> Option<Refusal> {
        if !self.malformed && self.age_minutes == 0 {
            return None;
        }
        let public = Channel::new("Public", PUBLIC_KEY);
        let plaintext = core::iter::once(&public)
            .chain(&self.watched)
            .filter(|channel| channel.hash == payload.channel_hash)
            .find_map(|channel| open_group(&channel.key, payload))?;
        if self.malformed && !well_formed(&plaintext) {
            return Some(Refusal::Malformed);
        }
        let timestamp = u32::from_le_bytes(plaintext.get(..4)?.try_into().ok()?);
        let limit_s = u32::from(self.age_minutes) * 60;
        (limit_s > 0 && clock_set(now_s) && timestamp.abs_diff(now_s) > limit_s)
            .then_some(Refusal::Old)
    }
}

/// Whether the clock has been set, so that times can be judged by it.
pub fn clock_set(now_s: u32) -> bool {
    now_s >= CLOCK_SET_AFTER
}

/// As the Dutch MeshCore firmware checks it: a time that isn't zero, and text
/// that is valid UTF-8 and not empty. Unlike it, the time isn't compared with
/// our clock, which may be set wrong: that is `filter age`, off by default. And
/// the text type must be plain: the official firmware shows no other in a
/// group, and made-up contents rarely have one. The plaintext is a 4-byte time,
/// a byte with the text type in its upper 6 bits, and the text, padded with zeroes.
fn well_formed(plaintext: &[u8]) -> bool {
    let [t0, t1, t2, t3, flags, text @ ..] = plaintext else {
        return false;
    };
    let timestamp = u32::from_le_bytes([*t0, *t1, *t2, *t3]);
    if timestamp == 0 {
        return false;
    }
    if flags >> 2 != 0 {
        return false;
    }
    let end = text
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(text.len());
    end > 0 && core::str::from_utf8(&text[..end]).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::{
        Aes128,
        cipher::{BlockCipherEncrypt, KeyInit},
    };
    use hmac::{Hmac, Mac};

    const NOW: u32 = 1_790_000_000;

    /// A group text as the official firmware sends it on `channel`.
    fn sealed(channel: &Channel, timestamp: u32, text: &[u8]) -> GroupEncryptedPayload {
        seal(
            channel,
            &[&timestamp.to_le_bytes()[..], &[0], text].concat(),
        )
    }

    fn seal(channel: &Channel, plaintext: &[u8]) -> GroupEncryptedPayload {
        let mut plaintext = plaintext.to_vec();
        plaintext.resize(plaintext.len().next_multiple_of(16), 0);
        let cipher = Aes128::new_from_slice(&channel.key[..16]).unwrap();
        for block in plaintext.as_chunks_mut::<16>().0 {
            cipher.encrypt_block(block.into());
        }
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&channel.key).unwrap();
        mac.update(&plaintext);
        let digest = mac.finalize().into_bytes();
        GroupEncryptedPayload {
            channel_hash: channel.hash,
            mac: [digest[0], digest[1]],
            ciphertext: plaintext,
        }
    }

    fn public() -> Channel {
        Channel::new("Public", PUBLIC_KEY)
    }

    fn both() -> ChannelFilter {
        ChannelFilter::new(true, 60)
    }

    #[test]
    fn channel_hashes_are_the_official_ones() {
        assert_eq!(public().hash, 0x11);
        // Its key is the start of the name's SHA-256, as in the apps.
        let test = Channel::hashtag("#test");
        assert_eq!(&test.key[..4], &Sha256::digest(b"#test")[..4]);
        assert!(test.key[16..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_good_message_passes() {
        let message = sealed(&public(), NOW - 30, "alice: hello".as_bytes());
        assert_eq!(both().check(&message, NOW), None);
        let message = sealed(&public(), NOW, "bob: 👋 ok".as_bytes());
        assert_eq!(both().check(&message, NOW), None);
    }

    #[test]
    fn bad_text_is_malformed() {
        for text in [&b"alice: \xff\xfe"[..], b"\xc0\x80", b""] {
            let message = sealed(&public(), NOW, text);
            assert_eq!(both().check(&message, NOW), Some(Refusal::Malformed));
        }
        let message = sealed(&public(), 0, b"alice: hi");
        assert_eq!(both().check(&message, NOW), Some(Refusal::Malformed));
        // A time far off is for `filter age` only: our clock may be wrong.
        for timestamp in [NOW - 8 * 24 * 3600, NOW + 8 * 24 * 3600] {
            let message = sealed(&public(), timestamp, b"alice: hi");
            assert_eq!(ChannelFilter::new(true, 0).check(&message, NOW), None);
        }
        // A text type other than plain, which no app shows.
        let plaintext = [&NOW.to_le_bytes()[..], &[1 << 2], b"alice: hi"].concat();
        let message = seal(&public(), &plaintext);
        assert_eq!(both().check(&message, NOW), Some(Refusal::Malformed));
        // Off, the same messages pass.
        let message = sealed(&public(), NOW, b"\xff");
        assert_eq!(ChannelFilter::new(false, 0).check(&message, NOW), None);
    }

    #[test]
    fn a_message_whose_mac_fails_is_not_judged() {
        // Junk on Public's hash byte, or a private channel that shares it.
        let mut message = sealed(&public(), NOW, b"\xff");
        message.mac[0] ^= 1;
        assert_eq!(both().check(&message, NOW), None);
    }

    #[test]
    fn an_unknown_channel_passes() {
        let message = sealed(&Channel::hashtag("#elsewhere"), 0, b"\xff");
        assert_eq!(both().check(&message, NOW), None);
    }

    #[test]
    fn a_watched_hashtag_channel_is_checked() {
        let channel = Channel::hashtag("#dutch");
        let mut filter = both();
        filter.watch("#dutch").unwrap();
        let message = sealed(&channel, NOW, b"\xff");
        assert_eq!(filter.check(&message, NOW), Some(Refusal::Malformed));
        assert!(filter.unwatch("#dutch"));
        assert_eq!(filter.check(&message, NOW), None);
    }

    #[test]
    fn old_and_early_messages_are_dropped_by_age() {
        let filter = ChannelFilter::new(false, 60);
        for (offset, refused) in [(-3601, true), (-3600, false), (3601, true), (120, false)] {
            let message = sealed(&public(), NOW.wrapping_add_signed(offset), b"alice: hi");
            let expected = refused.then_some(Refusal::Old);
            assert_eq!(filter.check(&message, NOW), expected, "{offset}");
        }
    }

    #[test]
    fn nothing_is_judged_by_a_clock_that_is_not_set() {
        // An unset clock counts the seconds since startup.
        let uptime = 5_000;
        let message = sealed(&public(), NOW, b"alice: hi");
        assert_eq!(both().check(&message, uptime), None);
        // Except a time of zero, which no sender gives.
        let message = sealed(&public(), 0, b"alice: hi");
        assert_eq!(both().check(&message, uptime), Some(Refusal::Malformed));
    }

    #[test]
    fn the_watch_list_is_bounded_and_round_trips() {
        let mut filter = both();
        for name in [
            "bots",
            "#",
            "#a b",
            "#a,b",
            "#0123456789012345678901234567890",
        ] {
            assert_eq!(filter.watch(name), Err(WatchError::Name), "{name}");
        }
        filter.set_watch_list("#a,#b,#c").unwrap();
        filter.watch("#a").unwrap();
        filter.watch("#d").unwrap();
        assert_eq!(filter.watch("#e"), Err(WatchError::Full));
        assert_eq!(filter.watch_list(), "#a,#b,#c,#d");
        let mut copy = ChannelFilter::new(true, 60);
        copy.set_watch_list(&filter.watch_list()).unwrap();
        assert_eq!(copy, filter);
        assert!(copy.set_watch_list("#a,b").is_err());
        assert_eq!(copy, filter);
    }
}
