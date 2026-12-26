//! What the person lets AI agents do, address by address. The screen of the
//! settings writes it; the server of the agents reads it again at each call,
//! and so does the window before it does what they ask.
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

/// The addresses not named, once what was said of them is lost.
const OTHERS: &str = "*";
const FILE: &str = "droits-agents.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Right {
    Read,
    Files,
    Draft,
    Sort,
    Send,
}

impl Right {
    pub const ALL: [Self; 5] = [Self::Read, Self::Files, Self::Draft, Self::Sort, Self::Send];

    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "Lire et chercher",
            Self::Files => "Ouvrir les pièces jointes",
            Self::Draft => "Préparer des brouillons",
            Self::Sort => "Ranger",
            Self::Send => "Envoyer",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Read => "Les mails de cette adresse, reçus et envoyés.",
            Self::Files => "Les fichiers joints aux mails.",
            Self::Draft => "Ils attendent dans tes brouillons. Rien ne part sans toi.",
            Self::Sort => "Marquer comme lu, suivre, archiver, mettre à la corbeille.",
            Self::Send => "Avec ta validation, rien ne part avant que tu l'aies relu.",
        }
    }

    /// Before the person says anything: agents read, and change nothing.
    fn at_first(self) -> bool {
        matches!(self, Self::Read | Self::Files)
    }
}

/// What becomes of a mail that an agent wants to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sending {
    Blocked,
    /// It waits for the person to accept it, in the window.
    Asked,
    /// It leaves at once.
    Direct,
}

impl Sending {
    pub const ALL: [Self; 3] = [Self::Blocked, Self::Asked, Self::Direct];

    pub fn name(self) -> &'static str {
        match self {
            Self::Blocked => "Bloqué",
            Self::Asked => "Avec ma validation",
            Self::Direct => "Direct",
        }
    }
}

/// `"validation"`, once the person wants to see each mail. A version from
/// before does not understand it, and forbids all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Condition {
    Validation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Answer {
    Plain(bool),
    With(Condition),
}

type Said = BTreeMap<String, BTreeMap<Right, Answer>>;

/// What is allowed at first, written down so that no other file can take that
/// name. Nothing is lost if it cannot be.
fn first(file: &Path) -> Said {
    let said =
        Said::from([(OTHERS.to_owned(), Right::ALL.map(|right| (right, Answer::Plain(right.at_first()))).into())]);
    if let Ok(mut file) = fs::File::create_new(file) {
        let _ = file.write_all(&serde_json::to_vec_pretty(&said).unwrap_or_default());
    }
    said
}

#[derive(Debug, Clone)]
pub struct Rights {
    file: PathBuf,
    /// Nothing when the file cannot be read: then all is forbidden.
    said: Option<Said>,
}

impl Rights {
    /// `data` is the folder of the app, common to all the accounts.
    pub fn open(data: &Path) -> Self {
        let file = data.join(FILE);
        let said = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(first(&file)),
            Err(_) => None,
        };
        Self { file, said }
    }

    /// Whether agents may do it. Opening a file or sorting a mail needs to
    /// read it first.
    pub fn allows(&self, address: &str, right: Right) -> bool {
        let on = |right| self.answer(address, right) != Answer::Plain(false);
        on(right) && (!matches!(right, Right::Files | Right::Sort) || on(Right::Read))
    }

    pub fn sending(&self, address: &str) -> Sending {
        match self.answer(address, Right::Send) {
            Answer::Plain(false) => Sending::Blocked,
            Answer::Plain(true) => Sending::Direct,
            Answer::With(Condition::Validation) => Sending::Asked,
        }
    }

    fn answer(&self, address: &str, right: Right) -> Answer {
        let Some(said) = &self.said else { return Answer::Plain(false) };
        let of = |name: &str| said.get(name)?.get(&right).copied();
        of(&address.to_lowercase()).or_else(|| of(OTHERS)).unwrap_or(Answer::Plain(right.at_first()))
    }

    pub fn set(&mut self, address: &str, right: Right, on: bool) -> Result<(), Error> {
        self.say(address, right, Answer::Plain(on))
    }

    pub fn set_sending(&mut self, address: &str, sending: Sending) -> Result<(), Error> {
        let answer = match sending {
            Sending::Blocked => Answer::Plain(false),
            Sending::Asked => Answer::With(Condition::Validation),
            Sending::Direct => Answer::Plain(true),
        };
        self.say(address, Right::Send, answer)
    }

    fn say(&mut self, address: &str, right: Right, answer: Answer) -> Result<(), Error> {
        // Others were set since this was read, by another window maybe.
        let mut said = Self::open(self.file.parent().unwrap_or(Path::new(""))).said;
        // What could not be read stays forbidden, but for what is said now.
        let nothing =
            || Said::from([(OTHERS.to_owned(), Right::ALL.map(|right| (right, Answer::Plain(false))).into())]);
        said.get_or_insert_with(nothing).entry(address.to_lowercase()).or_default().insert(right, answer);
        let bytes = serde_json::to_vec_pretty(&said).map_err(|error| Error::Storage(error.to_string()))?;
        // Whole or not at all: a cut leaves the previous file.
        let partial = self.file.with_extension("partiel");
        fs::write(&partial, bytes)?;
        fs::rename(&partial, &self.file)?;
        self.said = said;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_only_read_until_the_person_says_more() {
        let data = std::env::temp_dir().join(format!("mail-droits-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        let allowed = |address: &str| Right::ALL.map(|right| Rights::open(&data).allows(address, right));
        assert_eq!(allowed("a@x.example"), [true, true, false, false, false]);
        assert!(data.join(FILE).exists(), "aucun autre fichier ne peut prendre ce nom");
        assert_eq!(allowed("a@x.example"), [true, true, false, false, false]);

        let mut rights = Rights::open(&data);
        rights.set("A@x.example", Right::Send, true).unwrap();
        rights.set("a@x.example", Right::Sort, true).unwrap();
        rights.set("a@x.example", Right::Read, false).unwrap();
        assert_eq!(allowed("a@x.example"), [false, false, false, false, true]);
        assert_eq!(allowed("b@x.example"), [true, true, false, false, false]);

        // The file of a version from before says `true`.
        assert_eq!(Rights::open(&data).sending("a@x.example"), Sending::Direct);
        assert_eq!(Rights::open(&data).sending("b@x.example"), Sending::Blocked);
        rights.set_sending("a@x.example", Sending::Asked).unwrap();
        assert_eq!(Rights::open(&data).sending("a@x.example"), Sending::Asked);
        assert_eq!(allowed("a@x.example"), [false, false, false, false, true]);

        fs::write(data.join(FILE), "{").unwrap();
        assert_eq!(allowed("b@x.example"), [false; 5], "un fichier abîmé ne permet rien");
        Rights::open(&data).set("b@x.example", Right::Read, true).unwrap();
        assert_eq!(allowed("b@x.example"), [true, false, false, false, false]);
        assert_eq!(allowed("a@x.example"), [false; 5]);
        fs::remove_dir_all(data).unwrap();
    }
}
