//! Ce que la fenêtre demande à une boîte mail, sans savoir d'où viennent les
//! mails. `mail_store::Store` y répond avec une vraie boîte, `demo::Demo` avec de
//! faux mails.
pub mod accounts;
pub mod code;
pub mod demo;
pub mod rich;
pub mod search;
pub mod text;
pub mod threads;

pub use accounts::Accounts;
pub use rich::Bold;
pub use search::{Found, Search};
pub use threads::Thread;

use std::{
    collections::{BTreeSet, HashSet},
    fmt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// A mail among those of every account.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MailId {
    /// The number of its account.
    pub account: u32,
    /// Its id there.
    pub local: String,
}

/// The addresses, in lower case, whose mails stay out of the inbox. They are
/// put aside on this computer alone: nothing moves on the server.
pub type Blocked = HashSet<String>;

/// What a folder is for. Their names and ids belong to the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Spam,
    Trash,
    /// One the person made, or a label of Gmail, by its name with those it is
    /// in: `Maison/Travaux`. Two accounts may have the same.
    Own(&'static str),
}

impl Role {
    /// The folder of this name. The names are few and kept until the end.
    pub fn own(name: &str) -> Self {
        static NAMES: Mutex<BTreeSet<&str>> = Mutex::new(BTreeSet::new());
        let mut names = NAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let known = names.get(name).copied();
        Self::Own(known.unwrap_or_else(|| {
            let kept: &'static str = name.to_owned().leak();
            names.insert(kept);
            kept
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub role: Role,
    pub total: usize,
    pub unread: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Person {
    pub name: String,
    pub address: String,
}

/// Who keeps a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Google,
    Microsoft,
}

/// A mail as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Summary {
    pub id: MailId,
    pub folder: Role,
    pub from: Person,
    pub to: String,
    pub subject: String,
    /// The start of its text, on one line.
    pub preview: String,
    /// Epoch seconds.
    pub date: i64,
    pub seen: bool,
    pub starred: bool,
    pub attached: bool,
    /// The number of its conversation in its account, see [`threads`].
    pub thread: u64,
}

impl Summary {
    /// Whether it would be in the inbox, had its sender not been blocked.
    pub fn is_blocked(&self, blocked: &Blocked) -> bool {
        self.folder == Role::Inbox && !blocked.is_empty() && blocked.contains(&self.from.address.to_lowercase())
    }

    pub fn is_in(&self, place: Place, blocked: &Blocked) -> bool {
        let apart = || matches!(self.folder, Role::Trash | Role::Spam) || self.is_blocked(blocked);
        match place {
            Place::Folder(role) => self.folder == role && !self.is_blocked(blocked),
            Place::Blocked => self.is_blocked(blocked),
            Place::Starred => self.starred && !apart(),
            Place::Everywhere => !apart(),
        }
    }
}

/// A mail as it is read. What changes about it is in its `Summary`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: MailId,
    pub folder: Role,
    pub from: Person,
    pub to: String,
    pub cc: String,
    /// Known of a draft alone: no one else is told.
    pub bcc: String,
    pub subject: String,
    pub date: i64,
    /// Its text, for an answer and for a mail without a page.
    pub body: String,
    pub page: Option<Arc<Page>>,
    pub attachments: Vec<Attachment>,
    /// Known of a draft alone, see [`Draft::files`].
    pub files: Vec<Joined>,
    /// Where the sender asks the answers to go. Empty when that is to them.
    pub reply_to: Vec<String>,
    /// The addresses it went to: `to` says their names.
    pub went_to: Vec<String>,
    /// The addresses it was copied to, for all to see: `cc` says their names.
    pub copied_to: Vec<String>,
    /// Known of a draft alone, see [`Draft::answers`].
    pub answers: Option<MailId>,
    /// The same, see [`Draft::instead_of`].
    pub instead_of: Option<String>,
    /// The same, see [`Draft::bold`].
    pub bold: Bold,
}

/// A mail laid out by its sender, made harmless: see `mail_store::page`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub html: String,
    /// The images that came inside the mail. The page asks for them by their
    /// place here: `image/0`.
    pub images: Vec<Picture>,
    /// Whether it wants images from the internet, which tell its sender that
    /// it was read.
    pub remote: bool,
    /// Then what tells this mail from all others. Empty otherwise.
    pub print: String,
    /// Where the links lead whose text names another site. The page has their
    /// place here instead: `lien/0`.
    pub lying: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// `image/png`
    pub kind: String,
    pub bytes: Vec<u8>,
}

/// A file that came with a mail. Its place in the list names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub bytes: u64,
}

/// A file that goes with a draft: a copy the app made of it, so that the draft
/// keeps it whatever becomes of the first one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub name: String,
    pub bytes: u64,
    pub path: PathBuf,
}

/// What the files of a mail may weigh together: neither Gmail nor Outlook
/// takes more.
pub const MOST_JOINED: u64 = 25_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub to: String,
    pub cc: String,
    /// Those the others are not told of.
    pub bcc: String,
    pub subject: String,
    pub body: String,
    /// The mail it answers.
    pub answers: Option<MailId>,
    /// Who wrote that mail, when they ask that the answer go elsewhere.
    pub instead_of: Option<String>,
    pub files: Vec<Joined>,
    /// The parts of the text in bold.
    pub bold: Bold,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && [&self.to, &self.cc, &self.bcc, &self.subject, &self.body].iter().all(|field| field.trim().is_empty())
    }
}

/// A mail that an agent asks to send, until the person answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: MailId,
    pub draft: Draft,
    /// Epoch seconds.
    pub date: i64,
}

/// Where to look. The trash, the spam and the blocked mails are apart: only
/// their own places show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Folder(Role),
    /// The received mails whose sender is blocked.
    Blocked,
    /// The starred ones of every folder.
    Starred,
    /// Every folder.
    Everywhere,
}

impl Place {
    /// Whether a conversation there is one line. Elsewhere each mail is looked
    /// for alone: found, starred, or put out of the way.
    pub fn has_threads(self) -> bool {
        matches!(self, Self::Folder(Role::Inbox | Role::Sent | Role::Archive | Role::Own(_)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub place: Place,
    /// See [`Search`]. None finds every mail.
    pub search: Option<Search>,
    pub unread_only: bool,
    /// Listed even once read: the mail open must not leave under the reader.
    pub keep: Option<MailId>,
    pub blocked: Arc<Blocked>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Seen(bool),
    Starred(bool),
    Move(Role),
}

/// How a mail was before a change, for `Mailbox::undo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Before {
    pub id: MailId,
    /// Its id since the change: a mail moved may take another.
    pub now: MailId,
    pub folder: Role,
    pub seen: bool,
    pub starred: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The mail is no longer there.
    Missing,
    /// The server cannot be reached.
    Offline,
    /// The server refuses the key of the account.
    SignIn,
    /// Not possible, and why.
    Refused(String),
    Storage(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Missing => f.write_str("Ce mail n'existe plus."),
            Error::Offline => f.write_str("Le serveur ne répond pas. Vérifie ta connexion internet."),
            Error::SignIn => f.write_str("L'accès à la boîte mail est refusé. Reconnecte-toi."),
            Error::Refused(why) | Error::Storage(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Storage(error.to_string())
    }
}

/// What an exchange with the server did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exchange {
    /// The mails that left.
    pub sent: usize,
    /// Those still to leave.
    pub waiting: usize,
    /// The subjects of those the server refused. They are drafts again.
    pub refused: Vec<String>,
    /// The changes the server did not take: they show here alone.
    pub held: usize,
    /// Whether the service keeps this mailbox from sending from here. Those
    /// that were leaving are in `refused`.
    pub blocked: bool,
    /// Older mails are still to come, and another exchange brings some.
    pub goes_on: bool,
    /// Since when all the mails are here, in epoch seconds, while older ones
    /// are still to come.
    pub since: Option<i64>,
}

/// One account, which knows its mails by their local ids. These calls may read the disk: never on the interface's
/// thread.
pub trait Mailbox: Send + Sync {
    /// The one that tells it from the other accounts.
    fn number(&self) -> u32;
    /// Whose mails these are.
    fn owner(&self) -> Person;
    /// None for those of the tests.
    fn service(&self) -> Option<Service>;
    /// The inbox is counted without the blocked mails.
    fn folders(&self, blocked: &Blocked) -> Result<Vec<Folder>, Error>;
    /// The mails that are what is asked, in any order, and where what is
    /// searched is in each.
    fn find(&self, query: &Query) -> Result<Vec<(Found, Arc<Summary>)>, Error>;
    /// The part of a mail that holds one of these words, when its text does.
    fn passage(&self, id: &str, words: &[String]) -> Result<Option<String>, Error> {
        Ok(text::passage(&self.read(id)?.body, words))
    }
    /// The mails of `find`, the latest first.
    fn list(&self, query: &Query) -> Result<Vec<Arc<Summary>>, Error> {
        let mut list: Vec<_> = self.find(query)?.into_iter().map(|(_, mail)| mail).collect();
        list.sort_by_key(|mail| std::cmp::Reverse(mail.date));
        Ok(list)
    }
    /// The mails of these conversations, in any order, but for the drafts, the
    /// trash and the spam. One in several folders comes once, as it is in
    /// `first` if it is there.
    fn of_threads(&self, threads: &HashSet<u64>, first: Role) -> Result<Vec<Arc<Summary>>, Error>;
    /// The conversation a mail is in. None for a draft.
    fn thread(&self, id: &str) -> Result<Option<u64>, Error>;
    /// Those its sent mails went to, once for each mail.
    fn written_to(&self) -> Result<Vec<Person>, Error>;
    fn read(&self, id: &str) -> Result<Message, Error>;
    /// What is in the attachment at this place of the list of `read`.
    fn attachment(&self, id: &str, at: usize) -> Result<Vec<u8>, Error>;
    fn change(&self, id: &str, change: Change) -> Result<Before, Error>;
    fn undo(&self, before: Before) -> Result<(), Error>;
    /// The same change to many mails at once, with what became of each.
    fn change_all(&self, ids: &[String], change: Change) -> Vec<Result<Before, Error>> {
        ids.iter().map(|id| self.change(id, change)).collect()
    }
    /// Takes many changes back at once.
    fn undo_all(&self, before: Vec<Before>) -> Result<(), Error> {
        before.into_iter().try_for_each(|one| self.undo(one))
    }
    /// Saves over the draft `id`, or a new one. Answers its id.
    fn save_draft(&self, id: Option<&str>, draft: Draft) -> Result<String, Error>;
    /// Forgets a draft for good, which only this app keeps.
    fn drop_draft(&self, id: &str) -> Result<(), Error>;
    /// Whether a mail could be sent as it is, for one that waits before.
    fn check(&self, draft: &Draft) -> Result<(), Error>;
    /// Takes the mail to send, which was the draft `id`. It leaves at the
    /// next exchange, even after a restart.
    fn send(&self, id: Option<&str>, draft: Draft) -> Result<(), Error>;
    /// The mails that agents ask to send, the oldest first. Answers at once.
    fn requests(&self) -> Vec<Request> {
        Vec::new()
    }
    /// Sends one of them, as the person saw it, or drops it.
    fn answer(&self, _request: &Request, _send: bool) -> Result<(), Error> {
        Err(Error::Missing)
    }
    /// Whether an agent asked for the new mails, or the server told of some,
    /// since the last time this was asked. Answers at once.
    fn is_wanted(&self) -> bool {
        false
    }
    /// Whether the server tells of the new mails as they come: they need not be
    /// asked for as often.
    fn is_listening(&self) -> bool {
        false
    }
    /// Sends what waits, and with `whole` brings the rest up to date. Long:
    /// on a thread of its own, while the other calls go on.
    fn exchange(&self, whole: bool) -> Result<Exchange, Error>;
}
