//! The mails whose images from the internet the person asked for, for each of
//! their addresses. Never a sender: their next mail would tell them it is read.
use crate::whole;
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const FILE: &str = "images.json";

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    address: String,
    /// What tells each mail from all others, see `Page::print`.
    mails: BTreeSet<String>,
}

pub struct Images {
    /// None for the fake mailboxes: nothing is written.
    file: Option<PathBuf>,
    entries: Vec<Entry>,
}

impl Images {
    /// `data` is the folder of the app, common to all the accounts.
    pub fn open(data: Option<&Path>) -> Self {
        let file = data.map(|data| data.join(FILE));
        // One that cannot be understood is put aside: they are asked for again.
        let entries = file.as_ref().and_then(|file| whole::read(file).ok()).unwrap_or_default().0;
        Self { file, entries }
    }

    /// The mails of this address that show theirs.
    pub fn of(&self, address: &str) -> BTreeSet<String> {
        self.entries.iter().find(|entry| entry.address == address).map(|entry| entry.mails.clone()).unwrap_or_default()
    }

    pub fn show(&mut self, address: &str, mails: Vec<String>) -> Result<(), Error> {
        match self.entries.iter_mut().find(|entry| entry.address == address) {
            Some(entry) => entry.mails.extend(mails),
            None => self.entries.push(Entry { address: address.to_owned(), mails: mails.into_iter().collect() }),
        }
        self.keep()
    }

    /// The address leaves this computer.
    pub fn forget(&mut self, address: &str) -> Result<(), Error> {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.address != address);
        if self.entries.len() == before { Ok(()) } else { self.keep() }
    }

    fn keep(&self) -> Result<(), Error> {
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = serde_json::to_vec(&self.entries).map_err(|error| Error::Storage(error.to_string()))?;
        whole::write(file, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_is_found_again_until_its_address_leaves() {
        let folder = std::env::temp_dir().join(format!("mail-images-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut images = Images::open(Some(&folder));
        images.show("a@x.example", vec!["1".into(), "2".into()]).unwrap();
        images.show("a@x.example", vec!["2".into(), "3".into()]).unwrap();
        images.show("b@x.example", vec!["4".into()]).unwrap();
        let mut images = Images::open(Some(&folder));
        assert_eq!(images.of("a@x.example").into_iter().collect::<Vec<_>>(), ["1", "2", "3"]);
        assert!(!images.of("b@x.example").contains("1") && images.of("c@x.example").is_empty());
        images.forget("a@x.example").unwrap();
        let images = Images::open(Some(&folder));
        assert_eq!((images.of("a@x.example").len(), images.of("b@x.example").len()), (0, 1));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
