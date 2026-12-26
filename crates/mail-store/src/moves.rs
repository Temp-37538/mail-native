//! The moves of a Gmail mailbox, which this program asks of Gmail itself.
//!
//! Neverest makes a move of an addition and a deletion, in the order the
//! folders come. Gmail keeps a single copy of a mail and gives it several
//! folders: deleting it from the trash or from the spam deletes it for good,
//! wherever it was added before. So Neverest may neither add nor delete there,
//! and what is asked here waits in a file until Gmail moves the mail, whole.
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::PathBuf};

pub const FILE: &str = "deplacements.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub seq: i64,
    pub from: String,
    pub to: String,
    /// Its number in the folder it leaves.
    pub uid: String,
    /// Gmail was asked: only the next reception tells where it is.
    #[serde(default)]
    pub asked: bool,
}

pub struct Moves {
    file: PathBuf,
    moves: Vec<Move>,
    /// Moves on at each change.
    pub version: u64,
    /// Many changes are made: they are written together, by [`Moves::save`].
    is_held: bool,
}

impl Moves {
    pub fn open(file: PathBuf) -> Result<Self, Error> {
        let mut moves = Self { file, moves: Vec::new(), version: 0, is_held: false };
        moves.read_again()?;
        Ok(moves)
    }

    /// Takes what another program may have written since.
    pub fn read_again(&mut self) -> Result<(), Error> {
        let moves = match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| Error::Storage(format!("Déplacements illisibles : {}", self.file.display())))?,
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            // Held for a moment: taken as empty, the next save would erase it.
            Err(error) => return Err(error.into()),
        };
        if moves != self.moves {
            (self.moves, self.version) = (moves, self.version + 1);
        }
        Ok(())
    }

    /// Whole or not at all: a cut leaves the previous file.
    fn write(&mut self) -> Result<(), Error> {
        self.version += 1;
        if self.is_held {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&self.moves).map_err(|error| Error::Storage(error.to_string()))?;
        let partial = self.file.with_extension("partiel");
        fs::write(&partial, bytes)?;
        Ok(fs::rename(&partial, &self.file)?)
    }

    /// Writes what follows only once, at the next [`Moves::save`].
    pub fn hold(&mut self) {
        self.is_held = true;
    }

    /// Writes what was held. All of it is forgotten if it cannot be.
    pub fn save(&mut self) -> Result<(), Error> {
        self.is_held = false;
        let written = self.write();
        if written.is_err() {
            self.read_again()?;
        }
        written
    }

    /// In the order they were asked.
    pub fn all(&self) -> &[Move] {
        &self.moves
    }

    /// The one that brings this mail to this folder.
    pub fn to(&self, seq: i64, folder: &str) -> Option<&Move> {
        self.moves.iter().rev().find(|one| one.seq == seq && one.to == folder)
    }

    pub fn add(&mut self, one: Move) -> Result<(), Error> {
        self.moves.push(one);
        self.write()
    }

    /// Sends elsewhere a mail Gmail was not asked to move yet. Back where it
    /// is, there is nothing left to ask.
    pub fn redirect(&mut self, one: &Move, to: &str) -> Result<(), Error> {
        if let Some(at) = self.moves.iter().position(|known| known == one) {
            if one.from == to {
                self.moves.remove(at);
            } else {
                self.moves[at].to = to.to_owned();
            }
        }
        self.write()
    }

    /// Takes the moves to ask, by the folders they leave and reach.
    pub fn ask(&mut self) -> Result<BTreeMap<(String, String), Vec<String>>, Error> {
        let mut groups: BTreeMap<_, Vec<String>> = BTreeMap::new();
        for one in &mut self.moves {
            one.asked = true;
            groups.entry((one.from.clone(), one.to.clone())).or_default().push(one.uid.clone());
        }
        if !groups.is_empty() {
            self.write()?;
        }
        Ok(groups)
    }

    /// What Gmail could not be asked waits again.
    pub fn wait(&mut self, (from, to): &(String, String)) -> Result<(), Error> {
        for one in self.moves.iter_mut().filter(|one| one.from == *from && one.to == *to) {
            one.asked = false;
        }
        self.write()
    }

    pub fn retain(&mut self, keep: impl FnMut(&Move) -> bool) -> Result<(), Error> {
        let before = self.moves.len();
        self.moves.retain(keep);
        if self.moves.len() == before { Ok(()) } else { self.write() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_waits_changes_and_is_taken_back() {
        let file = std::env::temp_dir().join(format!("mail-deplacements-{}.json", std::process::id()));
        let mut moves = Moves::open(file.clone()).unwrap();
        let one = Move { seq: 1, from: "INBOX".into(), to: "T".into(), uid: "7".into(), asked: false };
        moves.add(one.clone()).unwrap();
        moves.redirect(&one, "A").unwrap();
        let mut again = Moves::open(file.clone()).unwrap();
        assert_eq!(again.to(1, "A").map(|one| one.uid.as_str()), Some("7"));
        let route = ("INBOX".to_owned(), "A".to_owned());
        assert_eq!(again.ask().unwrap(), BTreeMap::from([(route.clone(), vec!["7".to_owned()])]));
        assert!(again.all()[0].asked);
        again.wait(&route).unwrap();
        let one = again.all()[0].clone();
        assert!(!one.asked);
        again.redirect(&one, "INBOX").unwrap();
        assert!(again.all().is_empty());
        // Many at once: on the disk once they all are.
        again.hold();
        for seq in 1..=3 {
            again.add(Move { seq, ..one.clone() }).unwrap();
        }
        assert!(Moves::open(file.clone()).unwrap().all().is_empty());
        again.save().unwrap();
        assert_eq!(Moves::open(file.clone()).unwrap().all(), again.all());
        fs::remove_file(file).unwrap();
    }
}
