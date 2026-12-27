//! The mails of one conversation. Each names the mail it answers: those joined
//! this way, near or far, are together, whether the mails between them are
//! here or not. Never by the subject alone: « Facture » comes every month.
use crate::Summary;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

/// The mails of a conversation. There are always several.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Thread {
    /// Those of the folder listed, the latest first: they move together.
    pub here: Vec<Arc<Summary>>,
    /// Those of every folder, the oldest first.
    pub all: Vec<Arc<Summary>>,
}

/// The number of a mail, from its `Message-ID`. It is kept on the disk: always
/// the same for the same one (FNV-1a).
pub fn key(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// A key is as good as its own hash.
#[derive(Default)]
struct Same(u64);

impl Hasher for Same {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 << 8) | u64::from(*byte);
        }
    }

    fn write_u64(&mut self, key: u64) {
        self.0 = key;
    }
}

/// Which mails are joined to others.
#[derive(Default)]
pub struct Joined {
    /// The place of each key among the next two.
    places: HashMap<u64, usize, BuildHasherDefault<Same>>,
    /// The way to the first of its conversation.
    up: Vec<usize>,
    /// The lowest key of the conversation, for the first of each.
    names: Vec<u64>,
}

impl Joined {
    fn place(&mut self, key: u64) -> usize {
        *self.places.entry(key).or_insert_with(|| {
            self.up.push(self.up.len());
            self.names.push(key);
            self.up.len() - 1
        })
    }

    fn first(&mut self, mut at: usize) -> usize {
        while self.up[at] != at {
            self.up[at] = self.up[self.up[at]];
            at = self.up[at];
        }
        at
    }

    /// A mail, and those it says it answers.
    pub fn join(&mut self, own: u64, answered: &[u64]) {
        for other in answered {
            let places = [own, *other].map(|key| self.place(key));
            let [one, other] = places.map(|place| self.first(place));
            self.up[other] = one;
            self.names[one] = self.names[one].min(self.names[other]);
        }
    }

    /// The number of the conversation this mail is in: its own when alone.
    pub fn thread(&mut self, own: u64) -> u64 {
        let Some(place) = self.places.get(&own).copied() else { return own };
        let first = self.first(place);
        self.names[first]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mails_that_answer_one_another_are_together() {
        let [a, b, c, d, e, gone] = ["a@x", "b@x", "c@x", "d@x", "e@x", "parti@x"].map(key);
        let mails: [(u64, &[u64]); 5] = [(c, &[b]), (a, &[]), (b, &[a]), (d, &[gone]), (e, &[gone])];
        let joined = |order: &[usize]| {
            let mut joined = Joined::default();
            order.iter().for_each(|at| joined.join(mails[*at].0, mails[*at].1));
            [a, b, c, d, e].map(|key| joined.thread(key))
        };
        let threads = joined(&[0, 1, 2, 3, 4]);
        assert!(threads[0] == threads[1] && threads[1] == threads[2]);
        // They answer the same mail, which is not here.
        assert!(threads[3] == threads[4] && threads[3] != threads[0]);
        // However they come, the number is the same.
        assert_eq!(joined(&[4, 3, 2, 1, 0]), threads);
        assert_eq!(Joined::default().thread(a), a);
    }

    #[test]
    fn mails_in_a_ring_or_that_answer_themselves_are_no_trouble() {
        let [a, b] = ["a@x", "b@x"].map(key);
        let mut joined = Joined::default();
        joined.join(a, &[b, a]);
        joined.join(b, &[a]);
        assert_eq!(joined.thread(a), joined.thread(b));
    }
}
