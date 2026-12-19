use alloc::collections::VecDeque;

/// The signatures of the newest packets. Only a newer packet pushes one out, never
/// time, or anyone could send a recorded packet again once it had passed.
#[derive(Debug)]
pub struct SeenPacketCache {
    max_entries: usize,
    entries: VecDeque<[u8; 8]>,
}

impl SeenPacketCache {
    /// Takes all its memory here, as growing later would fragment a small heap.
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: VecDeque::with_capacity(max_entries),
        }
    }

    /// Remembers a packet, unless it already was. Returns whether it is new.
    pub fn check_and_insert(&mut self, signature: [u8; 8]) -> bool {
        if self.contains(signature) {
            return false;
        }

        self.touch(signature);
        true
    }

    pub fn contains(&self, signature: [u8; 8]) -> bool {
        self.entries.contains(&signature)
    }

    /// Remembers a packet as the newest one.
    pub fn touch(&mut self, signature: [u8; 8]) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|seen_signature| *seen_signature == signature)
        {
            self.entries.remove(index);
        }
        if self.max_entries == 0 {
            return;
        }
        while self.entries.len() >= self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back(signature);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_exactly_its_capacity_in_the_memory_taken_at_the_start() {
        let signature = |index: u64| index.to_le_bytes();
        let mut cache = SeenPacketCache::new(1000);
        let taken = cache.entries.capacity();
        for index in 0..3000 {
            cache.touch(signature(index));
            // Again, as the newest one and an older one.
            cache.touch(signature(index));
            cache.touch(signature(index.saturating_sub(7)));
            assert_eq!(cache.entries.capacity(), taken);
        }

        assert_eq!(cache.entries.len(), 1000);
        assert!((2000..3000).all(|index| cache.contains(signature(index))));
        assert!(!cache.contains(signature(1999)));
    }
}
