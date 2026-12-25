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
            Self::Send => "Un agent peut alors envoyer un mail sans que tu le relises.",
        }
    }

    /// Before the person says anything: agents read, and change nothing.
    fn at_first(self) -> bool {
        matches!(self, Self::Read | Self::Files)
    }
}

type Said = BTreeMap<String, BTreeMap<Right, bool>>;

/// What is allowed at first, written down so that no other file can take that
/// name. Nothing is lost if it cannot be.
fn first(file: &Path) -> Said {
    let said = Said::from([(OTHERS.to_owned(), Right::ALL.map(|right| (right, right.at_first())).into())]);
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
        let Some(said) = &self.said else { return false };
        let of = |name: &str, right: Right| said.get(name)?.get(&right).copied();
        let address = address.to_lowercase();
        let on = |right| of(&address, right).or_else(|| of(OTHERS, right)).unwrap_or(right.at_first());
        on(right) && (!matches!(right, Right::Files | Right::Sort) || on(Right::Read))
    }

    pub fn set(&mut self, address: &str, right: Right, on: bool) -> Result<(), Error> {
        // Others were set since this was read, by another window maybe.
        let mut said = Self::open(self.file.parent().unwrap_or(Path::new(""))).said;
        // What could not be read stays forbidden, but for what is said now.
        let nothing = || Said::from([(OTHERS.to_owned(), Right::ALL.map(|right| (right, false)).into())]);
        said.get_or_insert_with(nothing).entry(address.to_lowercase()).or_default().insert(right, on);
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

        fs::write(data.join(FILE), "{").unwrap();
        assert_eq!(allowed("b@x.example"), [false; 5], "un fichier abîmé ne permet rien");
        Rights::open(&data).set("b@x.example", Right::Read, true).unwrap();
        assert_eq!(allowed("b@x.example"), [true, false, false, false, false]);
        assert_eq!(allowed("a@x.example"), [false; 5]);
        fs::remove_dir_all(data).unwrap();
    }
}
