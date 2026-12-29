//! The drafts, kept on this computer: not every server keeps those it is
//! given. A mail being sent stays among them, hidden, until it has left.
use crate::whole;
use mail_data::{Before, Draft, Error, Joined, MailId, Person, Role, Summary, text::preview};
use serde::{Deserialize, Serialize};
use std::{ops::Range, path::PathBuf, sync::Arc};

pub const FILE: &str = "brouillons.json";
const PREFIX: &str = "brouillon-";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    number: u64,
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub answers: Option<String>,
    /// What makes it follow that mail in a conversation, which may no longer
    /// be here, or be in another folder, as this one leaves.
    #[serde(default)]
    pub thread: Option<String>,
    /// See [`Draft::instead_of`].
    #[serde(default)]
    pub instead_of: Option<String>,
    /// See [`Draft::files`].
    #[serde(default)]
    pub files: Vec<File>,
    /// See [`Draft::bold`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bold: Vec<Range<usize>>,
    pub date: i64,
    #[serde(default)]
    starred: bool,
    /// The row of the queue it leaves by.
    #[serde(default)]
    pub leaving: Option<String>,
    /// Deleted, until the next start: this can be taken back.
    #[serde(default)]
    trashed: bool,
    /// Written by an agent, and as it left it: the agent may delete it.
    #[serde(default)]
    by_agent: bool,
    /// Sent by an agent that needs no one's word for it: it leaves only as long
    /// as that is so.
    #[serde(default)]
    pub unseen: bool,
    /// The request of an agent that it answers, see [`crate::requests`].
    #[serde(default)]
    pub request: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub bytes: u64,
    pub path: PathBuf,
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
    /// The name of the file that could not be understood, put aside.
    pub aside: Option<String>,
}

pub fn is_draft(id: &str) -> bool {
    id.starts_with(PREFIX)
}

impl Drafts {
    pub fn open(file: PathBuf, account: u32) -> Result<Self, Error> {
        let mut drafts = Self { file, entries: Vec::new(), account, aside: None };
        drafts.read_again()?;
        drafts.entries.retain(|entry| !entry.trashed);
        Ok(drafts)
    }

    /// Takes what another program may have written since.
    pub fn read_again(&mut self) -> Result<(), Error> {
        let (entries, aside) = whole::read(&self.file)?;
        self.entries = entries;
        self.aside = aside.or(self.aside.take());
        Ok(())
    }

    fn id(&self, local: &str) -> MailId {
        MailId { account: self.account, local: local.to_owned() }
    }

    fn write(&self) -> Result<(), Error> {
        let bytes = serde_json::to_vec_pretty(&self.entries).map_err(|error| Error::Storage(error.to_string()))?;
        whole::write(&self.file, &bytes)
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
            attached: !entry.files.is_empty(),
            // It is in none until it leaves.
            thread: 0,
        };
        self.entries.iter().filter(|entry| entry.is_listed()).map(|entry| Arc::new(summary(entry))).collect()
    }

    /// Saves over the draft `id`, or a new one.
    pub fn save(&mut self, id: Option<&str>, draft: Draft, date: i64) -> Result<String, Error> {
        let Draft { to, cc, bcc, subject, body, answers, instead_of, files, bold } = draft;
        let bold = bold.parts().to_vec();
        let files: Vec<_> = files.into_iter().map(|Joined { name, bytes, path }| File { name, bytes, path }).collect();
        let answers = answers.map(|id| id.local);
        let known = id.filter(|id| is_draft(id));
        let id = match known {
            Some(id) => {
                let entry = self.find(id)?;
                // What the person touched is theirs. An agent may have deleted
                // it while they were writing: it is back.
                let same = (&entry.to, &entry.cc, &entry.bcc, &entry.subject, &entry.body, &entry.files, &entry.bold)
                    == (&to, &cc, &bcc, &subject, &body, &files, &bold);
                (entry.by_agent, entry.trashed, entry.unseen) = (entry.by_agent && same, false, false);
                (entry.to, entry.cc, entry.bcc) = (to, cc, bcc);
                if entry.answers != answers {
                    entry.thread = None;
                }
                (entry.subject, entry.body, entry.answers, entry.date) = (subject, body, answers, date);
                (entry.instead_of, entry.files, entry.bold) = (instead_of, files, bold);
                id.to_owned()
            }
            None => {
                let number = self.entries.iter().map(|entry| entry.number).max().unwrap_or(0) + 1;
                let entry = Entry {
                    number,
                    to,
                    cc,
                    bcc,
                    subject,
                    body,
                    answers,
                    instead_of,
                    files,
                    bold,
                    date,
                    ..Entry::default()
                };
                self.entries.push(entry);
                format!("{PREFIX}{number}")
            }
        };
        self.write()?;
        Ok(id)
    }

    pub fn save_of_agent(&mut self, draft: Draft, date: i64) -> Result<String, Error> {
        let id = self.save(None, draft, date)?;
        self.find(&id)?.by_agent = true;
        self.write()?;
        Ok(id)
    }

    /// A mail that the person let an agent send, while it leaves.
    pub fn save_accepted(&mut self, request: &str, draft: Draft, date: i64) -> Result<String, Error> {
        let id = self.save(None, draft, date)?;
        self.find(&id)?.request = Some(request.to_owned());
        self.write()?;
        Ok(id)
    }

    /// Those that agents wrote and may delete.
    pub fn of_agents(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.by_agent && entry.is_listed())
    }

    /// Deletes one of those, and no other.
    pub fn drop_of_agent(&mut self, id: &str) -> Result<(), Error> {
        self.of_agents().find(|entry| entry.id() == id).ok_or(Error::Missing)?;
        self.change(id, None, Some(true)).map(drop)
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

    /// See [`Entry::thread`].
    pub fn set_thread(&mut self, id: &str, thread: String) -> Result<(), Error> {
        self.find(id)?.thread = Some(thread);
        self.write()
    }

    pub fn set_leaving(&mut self, id: &str, row: Option<String>) -> Result<(), Error> {
        let before = std::mem::replace(&mut self.find(id)?.leaving, row);
        let written = self.write();
        if written.is_err() {
            self.find(id)?.leaving = before;
        }
        written
    }

    pub fn set_unseen(&mut self, id: &str) -> Result<(), Error> {
        self.find(id)?.unseen = true;
        self.write()
    }

    /// The files of every draft, those deleted or leaving too.
    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.entries.iter().flat_map(|entry| &entry.files)
    }

    pub fn leaving(&self) -> Vec<Entry> {
        self.entries.iter().filter(|entry| entry.leaving.is_some()).cloned().collect()
    }

    pub fn remove(&mut self, id: &str) -> Result<(), Error> {
        self.entries.retain(|entry| entry.id() != id);
        self.write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn drafts_that_cannot_be_read_are_not_taken_as_none() {
        let folder = std::env::temp_dir().join(format!("mail-brouillons-tenus-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert!(Drafts::open(folder.join("absent.json"), 1).is_ok());
        assert!(Drafts::open(folder.clone(), 1).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_answer_that_goes_elsewhere_is_still_known_as_such() {
        let file = std::env::temp_dir().join(format!("mail-brouillons-ailleurs-{}.json", std::process::id()));
        let draft = Draft { instead_of: Some("lea@a.example".into()), ..Draft::default() };
        let id = Drafts::open(file.clone(), 1).unwrap().save(None, draft, 1).unwrap();
        let mut drafts = Drafts::open(file.clone(), 1).unwrap();
        assert_eq!(drafts.get(&id).unwrap().instead_of.as_deref(), Some("lea@a.example"));
        drafts.save(Some(&id), Draft::default(), 2).unwrap();
        assert_eq!(drafts.get(&id).unwrap().instead_of, None);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn an_agent_deletes_only_what_it_wrote() {
        let file = std::env::temp_dir().join(format!("mail-brouillons-{}.json", std::process::id()));
        let draft = |body: &str| Draft { body: body.into(), ..Draft::default() };
        let mut drafts = Drafts::open(file.clone(), 1).unwrap();
        let person = drafts.save(None, draft("le mien"), 1).unwrap();
        let [dropped, corrected, leaving] = ["a", "b", "c"].map(|body| drafts.save_of_agent(draft(body), 1).unwrap());
        drafts.save(Some(&corrected), draft("b, corrigé"), 2).unwrap();
        drafts.set_leaving(&leaving, Some("4".into())).unwrap();

        let mut drafts = Drafts::open(file.clone(), 1).unwrap();
        for kept in [&*person, &corrected, &leaving, "brouillon-9"] {
            assert_eq!(drafts.drop_of_agent(kept), Err(Error::Missing));
        }
        drafts.drop_of_agent(&dropped).unwrap();
        assert_eq!((drafts.of_agents().count(), drafts.drop_of_agent(&dropped)), (0, Err(Error::Missing)));

        // The person was writing over it.
        drafts.save(Some(&dropped), draft("a, repris"), 3).unwrap();
        let drafts = Drafts::open(file.clone(), 1).unwrap();
        assert_eq!(drafts.get(&dropped).unwrap().body, "a, repris");
        fs::remove_file(file).unwrap();
    }
}
