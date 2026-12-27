//! What the person ends their mails with, for each of their addresses.
use crate::whole;
use mail_data::{Error, rich::Bold};
use serde::{Deserialize, Serialize};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

const FILE: &str = "signatures.json";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signature {
    pub text: String,
    pub bold: Bold,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    address: String,
    text: String,
    #[serde(default)]
    bold: Vec<Range<usize>>,
}

pub struct Signatures {
    /// None for the fake mailboxes: nothing is written.
    file: Option<PathBuf>,
    entries: Vec<Entry>,
}

impl Signatures {
    /// `data` is the folder of the app, common to all the accounts.
    pub fn open(data: Option<&Path>) -> Self {
        let file = data.map(|data| data.join(FILE));
        // One that cannot be understood is put aside.
        let entries = file.as_ref().and_then(|file| whole::read(file).ok()).unwrap_or_default().0;
        Self { file, entries }
    }

    /// Empty when there is none.
    pub fn of(&self, address: &str) -> Signature {
        let entry = self.entries.iter().find(|entry| entry.address == address);
        entry.map_or_else(Signature::default, |Entry { text, bold, .. }| Signature {
            bold: Bold::of(bold.iter().cloned(), text),
            text: text.clone(),
        })
    }

    /// An empty one removes it.
    pub fn set(&mut self, address: &str, signature: Signature) -> Result<(), Error> {
        self.entries.retain(|entry| entry.address != address);
        let Signature { text, bold } = signature;
        if !text.trim().is_empty() {
            self.entries.push(Entry { address: address.to_owned(), text, bold: bold.parts().to_vec() });
        }
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = serde_json::to_vec_pretty(&self.entries).map_err(|error| Error::Storage(error.to_string()))?;
        whole::write(file, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_keeps_its_own() {
        let folder = std::env::temp_dir().join(format!("mail-signatures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut signatures = Signatures::open(Some(&folder));
        assert_eq!(signatures.of("a@x.example"), Signature::default());
        let one = Signature { text: "Léa\nAtelier".into(), bold: Bold::of(Some(0..4), "Léa") };
        signatures.set("a@x.example", one.clone()).unwrap();
        signatures.set("b@x.example", Signature { text: "B".into(), ..Signature::default() }).unwrap();
        signatures.set("b@x.example", Signature { text: " \n".into(), ..Signature::default() }).unwrap();
        let mut signatures = Signatures::open(Some(&folder));
        assert_eq!(signatures.of("a@x.example"), one);
        assert_eq!((signatures.of("b@x.example"), signatures.entries.len()), (Signature::default(), 1));
        signatures.set("a@x.example", Signature::default()).unwrap();
        assert!(Signatures::open(Some(&folder)).entries.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
