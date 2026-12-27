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
    /// Where the person wants it since Gmail was asked: once the answer is
    /// there, Gmail is asked again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<String>,
}

impl Move {
    /// The folder where the person sees the mail.
    pub fn goal(&self) -> &str {
        self.then.as_deref().unwrap_or(&self.to)
    }

    /// What is left to ask once Gmail left the mail where it was.
    pub fn stayed(self) -> Option<Self> {
        let to = self.then.filter(|then| *then != self.from)?;
        Some(Self { to, asked: false, then: None, ..self })
    }

    /// What is left to ask once Gmail moved the mail, which has this number in
    /// the folder it reached.
    pub fn arrived(self, uid: String) -> Option<Self> {
        Some(Self { seq: self.seq, from: self.to, to: self.then?, uid, asked: false, then: None })
    }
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

    /// The one that shows this mail in this folder.
    pub fn to(&self, seq: i64, folder: &str) -> Option<&Move> {
        self.moves.iter().rev().find(|one| one.seq == seq && one.goal() == folder)
    }

    pub fn add(&mut self, one: Move) -> Result<(), Error> {
        self.moves.push(one);
        self.write()
    }

    /// Sends elsewhere a mail on its way. Back where it is, there is nothing
    /// left to ask, unless Gmail already was.
    pub fn redirect(&mut self, one: &Move, to: &str) -> Result<(), Error> {
        if let Some(at) = self.moves.iter().position(|known| known == one) {
            if one.asked {
                self.moves[at].then = Some(to.to_owned()).filter(|to| *to != one.to);
            } else if one.from == to {
                self.moves.remove(at);
            } else {
                self.moves[at].to = to.to_owned();
            }
        }
        self.write()
    }

    /// Takes the moves to ask, by the folders they leave and reach. One that
    /// was asked and is to go elsewhere waits for the answer.
    pub fn ask(&mut self) -> Result<BTreeMap<(String, String), Vec<String>>, Error> {
        let mut groups: BTreeMap<_, Vec<String>> = BTreeMap::new();
        for one in self.moves.iter_mut().filter(|one| one.then.is_none()) {
            one.asked = true;
            groups.entry((one.from.clone(), one.to.clone())).or_default().push(one.uid.clone());
        }
        if !groups.is_empty() {
            self.write()?;
        }
        Ok(groups)
    }

    /// What Gmail could not be asked waits again. It may have heard all the
    /// same: only the next reception tells for one to go elsewhere.
    pub fn wait(&mut self, (from, to): &(String, String)) -> Result<(), Error> {
        for one in self.moves.iter_mut().filter(|one| one.from == *from && one.to == *to && one.then.is_none()) {
            one.asked = false;
        }
        self.write()
    }

    /// Gmail left these mails where they were. One to go elsewhere still does.
    pub fn refused(&mut self, (from, to): &(String, String), uids: &[String]) -> Result<(), Error> {
        self.replace(|one| {
            if one.from != *from || one.to != *to || !uids.contains(&one.uid) {
                return Some(one);
            }
            one.stayed()
        })
    }

    /// Puts in the place of each move what is left of it.
    pub fn replace(&mut self, left: impl FnMut(Move) -> Option<Move>) -> Result<(), Error> {
        let moves: Vec<_> = self.moves.iter().cloned().filter_map(left).collect();
        if moves == self.moves {
            return Ok(());
        }
        self.moves = moves;
        self.write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_waits_changes_and_is_taken_back() {
        let file = std::env::temp_dir().join(format!("mail-deplacements-{}.json", std::process::id()));
        let mut moves = Moves::open(file.clone()).unwrap();
        let one = Move { seq: 1, from: "INBOX".into(), to: "T".into(), uid: "7".into(), asked: false, then: None };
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

    #[test]
    fn a_move_gmail_was_asked_is_taken_back_after_the_answer() {
        let file = std::env::temp_dir().join(format!("mail-retours-{}.json", std::process::id()));
        let mut moves = Moves::open(file.clone()).unwrap();
        let one = Move { seq: 1, from: "INBOX".into(), to: "A".into(), uid: "7".into(), asked: false, then: None };
        moves.add(one.clone()).unwrap();
        let asked = moves.ask().unwrap();
        moves.redirect(&moves.all()[0].clone(), "INBOX").unwrap();
        // It shows at home, and is not asked twice, whatever Gmail heard.
        assert!(moves.to(1, "A").is_none() && moves.to(1, "INBOX").is_some());
        for route in asked.keys() {
            moves.wait(route).unwrap();
        }
        assert!(moves.ask().unwrap().is_empty());
        let mut again = Moves::open(file.clone()).unwrap();
        let back = again.all()[0].clone();
        assert_eq!(back.clone().stayed(), None);
        let home = Move { from: "A".into(), to: "INBOX".into(), uid: "9".into(), ..one.clone() };
        assert_eq!(back.clone().arrived("9".into()), Some(home));
        // Wanted where it goes after all, then elsewhere.
        again.redirect(&back, "A").unwrap();
        assert_eq!(again.all()[0].then, None);
        again.redirect(&again.all()[0].clone(), "T").unwrap();
        for (route, uids) in &asked {
            again.refused(route, uids).unwrap();
        }
        assert_eq!(again.all(), [Move { to: "T".into(), ..one }]);
        fs::remove_file(file).unwrap();
    }
}
