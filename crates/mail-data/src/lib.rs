//! Ce que la fenêtre demande à une boîte mail, sans savoir d'où viennent les
//! mails. `mail_store::Store` y répond avec une vraie boîte, `demo::Demo` avec de
//! faux mails.
pub mod demo;
pub mod text;

use std::{fmt, sync::Arc};

/// What a folder is for. Their names and ids belong to the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Spam,
    Trash,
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

/// A mail as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Summary {
    pub id: String,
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
}

/// A mail as it is read. What changes about it is in its `Summary`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub folder: Role,
    pub from: Person,
    pub to: String,
    pub subject: String,
    pub date: i64,
    pub body: String,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub to: String,
    pub subject: String,
    pub body: String,
    /// The mail it answers.
    pub answers: Option<String>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        [&self.to, &self.subject, &self.body].iter().all(|field| field.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Folder(Role),
    /// The starred ones of every folder but the trash and the spam.
    Starred,
    /// Every folder but the trash and the spam.
    Everywhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub place: Place,
    /// Each word must be somewhere in the mail, accents and case ignored.
    pub text: String,
    pub unread_only: bool,
    /// Listed even once read: the mail open must not leave under the reader.
    pub keep: Option<String>,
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
    pub id: String,
    /// Its id since the change: a mail moved may take another.
    pub now: String,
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
}

/// One account. These calls may read the disk: never on the interface's
/// thread.
pub trait Mailbox: Send + Sync {
    /// Whose mails these are.
    fn owner(&self) -> Person;
    fn folders(&self) -> Result<Vec<Folder>, Error>;
    /// The latest first.
    fn list(&self, query: &Query) -> Result<Vec<Arc<Summary>>, Error>;
    fn read(&self, id: &str) -> Result<Message, Error>;
    fn change(&self, id: &str, change: Change) -> Result<Before, Error>;
    fn undo(&self, before: Before) -> Result<(), Error>;
    /// Saves over the draft `id`, or a new one. Answers its id.
    fn save_draft(&self, id: Option<&str>, draft: Draft) -> Result<String, Error>;
    /// Takes the mail to send, which was the draft `id`. It leaves at the
    /// next exchange, even after a restart.
    fn send(&self, id: Option<&str>, draft: Draft) -> Result<(), Error>;
    /// Sends what waits, and with `whole` brings the rest up to date. Long:
    /// on a thread of its own, while the other calls go on.
    fn exchange(&self, whole: bool) -> Result<Exchange, Error>;
}
