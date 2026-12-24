//! The drafts, kept on this computer: not every server keeps those it is
//! given. A mail being sent stays among them, hidden, until it has left.
use mail_data::{Before, Draft, Error, MailId, Person, Role, Summary, text::preview};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Arc};

pub const FILE: &str = "brouillons.json";
const PREFIX: &str = "brouillon-";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    number: u64,
    pub to: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub answers: Option<String>,
    pub date: i64,
    #[serde(default)]
    starred: bool,
    /// The row of the queue it leaves by.
    #[serde(default)]
    pub leaving: Option<String>,
    /// Deleted, until the next start: this can be taken back.
    #[serde(default)]
    trashed: bool,
}

impl Entry {
    pub fn id(&self) -> String {
        format!("{PREFIX}{}", self.number)
    }

    fn is_listed(&self) -> bool {
        !self.trashed && self.leaving.is_none()
    }
}

pub struct Drafts {
    file: PathBuf,
    entries: Vec<Entry>,
    /// The number of the account.
    account: u32,
}

pub fn is_draft(id: &str) -> bool {
    id.starts_with(PREFIX)
}

impl Drafts {
    pub fn open(file: PathBuf, account: u32) -> Result<Self, Error> {
        let mut entries: Vec<Entry> = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| Error::Storage(format!("Brouillons illisibles : {}", file.display())))?,
            Err(_) => Vec::new(),
        };
        entries.retain(|entry| !entry.trashed);
        Ok(Self { file, entries, account })
    }

    fn id(&self, local: &str) -> MailId {
        MailId { account: self.account, local: local.to_owned() }
    }

    /// Whole or not at all: a cut leaves the previous file.
    fn write(&self) -> Result<(), Error> {
        let bytes = serde_json::to_vec_pretty(&self.entries).map_err(|error| Error::Storage(error.to_string()))?;
        let partial = self.file.with_extension("partiel");
        fs::write(&partial, bytes)?;
        Ok(fs::rename(&partial, &self.file)?)
    }

    fn find(&mut self, id: &str) -> Result<&mut Entry, Error> {
        self.entries.iter_mut().find(|entry| entry.id() == id).ok_or(Error::Missing)
    }

    pub fn get(&self, id: &str) -> Result<&Entry, Error> {
        self.entries.iter().find(|entry| entry.id() == id).ok_or(Error::Missing)
    }

    pub fn listed(&self, owner: &Person) -> Vec<Arc<Summary>> {
        let summary = |entry: &Entry| Summary {
            id: self.id(&entry.id()),
            folder: Role::Drafts,
            from: owner.clone(),
            to: entry.to.clone(),
            subject: entry.subject.clone(),
            preview: preview(&entry.body),
            date: entry.date,
            seen: true,
            starred: entry.starred,
            attached: false,
        };
        self.entries.iter().filter(|entry| entry.is_listed()).map(|entry| Arc::new(summary(entry))).collect()
    }

    /// Saves over the draft `id`, or a new one.
    pub fn save(&mut self, id: Option<&str>, draft: Draft, date: i64) -> Result<String, Error> {
        let Draft { to, subject, body, answers } = draft;
        let answers = answers.map(|id| id.local);
        let known = id.filter(|id| is_draft(id));
        let id = match known {
            Some(id) => {
                let entry = self.find(id)?;
                (entry.to, entry.subject, entry.body, entry.answers, entry.date) = (to, subject, body, answers, date);
                id.to_owned()
            }
            None => {
                let number = self.entries.iter().map(|entry| entry.number).max().unwrap_or(0) + 1;
                let entry =
                    Entry { number, to, subject, body, answers, date, starred: false, leaving: None, trashed: false };
                self.entries.push(entry);
                format!("{PREFIX}{number}")
            }
        };
        self.write()?;
        Ok(id)
    }

    pub fn change(&mut self, id: &str, starred: Option<bool>, trashed: Option<bool>) -> Result<Before, Error> {
        let whole = self.id(id);
        let entry = self.find(id)?;
        let before = Before { id: whole.clone(), now: whole, folder: Role::Drafts, seen: true, starred: entry.starred };
        entry.starred = starred.unwrap_or(entry.starred);
        entry.trashed = trashed.unwrap_or(entry.trashed);
        self.write()?;
        Ok(before)
    }

    pub fn set_leaving(&mut self, id: &str, row: Option<String>) -> Result<(), Error> {
        self.find(id)?.leaving = row;
        self.write()
    }

    pub fn leaving(&self) -> Vec<Entry> {
        self.entries.iter().filter(|entry| entry.leaving.is_some()).cloned().collect()
    }

    pub fn remove(&mut self, id: &str) -> Result<(), Error> {
        self.entries.retain(|entry| entry.id() != id);
        self.write()
    }
}
