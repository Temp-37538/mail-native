//! What an agent asks to change, once the person allowed it.
//!
//! The drafts and the moves of a mailbox are in the hands of one program at a
//! time, which holds its lock. With the window open, the server of the agents
//! leaves its asks in a folder and the window does them; otherwise it does them
//! itself. Either way [`Store::grant`] looks at the rights first.
use crate::{Account, Home, Right, Rights, Store, store::recipients};
use mail_data::{Change, Draft, Error, Mailbox, Role};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, TryLockError},
    path::PathBuf,
    sync::{Arc, Weak},
    thread::{sleep, spawn},
    time::{Duration, Instant, SystemTime},
};

const LOCK: &str = "fenetre.verrou";
const FOLDER: &str = "demandes";
const EVERY: Duration = Duration::from_millis(400);
/// How long an agent waits for the window.
const PATIENCE: Duration = Duration::from_secs(30);
/// An ask older than this was given up: doing it now would surprise.
const OLD: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sorting {
    Read,
    Unread,
    Star,
    Unstar,
    Archive,
    Trash,
    Inbox,
}

/// A mail as Himalaya names it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Named {
    pub mailbox: String,
    pub message_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Written {
    pub to: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub answers: Option<Named>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ask {
    Draft(Written),
    /// Deletes a draft that an agent wrote.
    Discard {
        draft: String,
    },
    Send(Written),
    Sort {
        mail: Named,
        action: Sorting,
    },
}

impl Ask {
    fn right(&self) -> Right {
        match self {
            Self::Draft(_) | Self::Discard { .. } => Right::Draft,
            Self::Send(_) => Right::Send,
            Self::Sort { .. } => Right::Sort,
        }
    }

    /// Whether the mail server has nothing to learn of it.
    fn is_local(&self) -> bool {
        self.right() == Right::Draft
    }
}

/// Takes the lock of a mailbox, if no other program has it.
pub fn take(home: &Home) -> std::io::Result<Option<File>> {
    // Windows locks only what is open to be read or written, not to be added to.
    let file = File::options().read(true).write(true).create(true).truncate(false).open(home.data.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl Store {
    /// Does what an agent asks, if the person lets it. Answers the agent.
    fn grant(&self, ask: Ask) -> Result<String, Error> {
        let address = self.account().address.clone();
        let right = ask.right();
        let rights = Rights::open(&self.home().common());
        if !rights.allows(&address, right) {
            return Err(Error::Refused(refusal(right, &address)));
        }
        let draft = |written: Written| -> Result<Draft, Error> {
            let Written { to, subject, body, answers } = written;
            // As the person will see them, each address in sight.
            let to = if to.trim().is_empty() { to } else { recipients(&to)?.join(", ") };
            // To answer a mail tells what is in it.
            if answers.is_some() && !rights.allows(&address, Right::Read) {
                return Err(Error::Refused(refusal(Right::Read, &address)));
            }
            let answers = answers.map(|mail| self.named(&mail.mailbox, &mail.message_id)).transpose()?;
            Ok(Draft { to, subject, body, answers })
        };
        match ask {
            Ask::Draft(written) => {
                let id = self.save_of_agent(draft(written)?)?;
                Ok(format!(
                    "Saved as {id} in the drafts of the Mail window. Nothing was sent: the user sends it or not."
                ))
            }
            Ask::Discard { draft } => match self.drop_of_agent(&draft) {
                Ok(()) => Ok("The draft is deleted.".into()),
                Err(Error::Missing) => Err(Error::Refused(
                    "No draft of yours has this id. One that the user wrote, corrected or sent is theirs: only they \
                     can delete it."
                        .into(),
                )),
                Err(error) => Err(error),
            },
            Ask::Send(written) => {
                self.send(None, draft(written)?)?;
                Ok("The mail is leaving.".into())
            }
            Ask::Sort { mail, action } => {
                let change = match action {
                    Sorting::Read => Change::Seen(true),
                    Sorting::Unread => Change::Seen(false),
                    Sorting::Star => Change::Starred(true),
                    Sorting::Unstar => Change::Starred(false),
                    Sorting::Archive => Change::Move(Role::Archive),
                    Sorting::Trash => Change::Move(Role::Trash),
                    Sorting::Inbox => Change::Move(Role::Inbox),
                };
                let before = self.change(&self.named(&mail.mailbox, &mail.message_id)?.local, change)?;
                let folder = before.now.local.split_once('@').map_or("", |(_, folder)| folder);
                Ok(format!("Done. The mail is in the mailbox `{folder}`."))
            }
        }
    }
}

pub fn refusal(right: Right, address: &str) -> String {
    format!(
        "The user does not allow this for {address}. Only they can, in the Mail window: Réglages, IA, « {} ». Tell \
         them, and do not look for another way.",
        right.name()
    )
}

fn folder(home: &Home) -> PathBuf {
    home.data.join(FOLDER)
}

/// Has the window do what agents ask, as long as it has this mailbox.
pub fn watch(store: &Arc<Store>) {
    let store: Weak<Store> = Arc::downgrade(store);
    spawn(move || {
        while let Some(store) = store.upgrade() {
            answer_all(&store);
            drop(store);
            sleep(EVERY);
        }
    });
}

fn answer_all(store: &Store) {
    for entry in fs::read_dir(folder(store.home())).into_iter().flatten().flatten() {
        let (asked, taken) = (entry.path(), entry.path().with_extension("pris"));
        let written = entry.metadata().and_then(|data| data.modified());
        // A clock set back makes it young.
        let is_old = |time| SystemTime::now().duration_since(time).unwrap_or_default() > OLD;
        if written.map_or(true, is_old) {
            let _ = fs::remove_file(asked);
            continue;
        }
        // Whoever renames it does it: once, even with two windows.
        if asked.extension().is_none_or(|kind| kind != "json") || fs::rename(&asked, &taken).is_err() {
            continue;
        }
        let ask = fs::read(&taken).ok().and_then(|bytes| serde_json::from_slice::<Ask>(&bytes).ok());
        let answer = ask.map_or_else(|| Err("Unreadable.".into()), |ask| store.grant(ask).map_err(|e| e.to_string()));
        let partial = asked.with_extension("partiel");
        let written = serde_json::to_vec(&answer).map(|bytes| fs::write(&partial, bytes));
        if matches!(written, Ok(Ok(()))) {
            let _ = fs::rename(&partial, asked.with_extension("reponse"));
        }
        let _ = fs::remove_file(taken);
    }
}

/// Has it done, by the window or here. Answers the agent.
pub fn ask(home: &Home, account: &Account, ask: Ask) -> Result<String, String> {
    let told = |error: std::io::Error| format!("This computer refuses: {error}");
    if let Some(store) = Store::open_alone(home.clone(), account.clone()).map_err(|error| error.to_string())? {
        return alone(&store, ask);
    }
    fs::create_dir_all(folder(home)).map_err(told)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let asked = folder(home).join(format!("{}-{}.json", std::process::id(), now.as_nanos()));
    let answered = asked.with_extension("reponse");
    let partial = asked.with_extension("partiel");
    fs::write(&partial, serde_json::to_vec(&ask).map_err(|error| error.to_string())?).map_err(told)?;
    fs::rename(&partial, &asked).map_err(told)?;
    let start = Instant::now();
    loop {
        if let Ok(bytes) = fs::read(&answered) {
            let _ = fs::remove_file(&answered);
            let answer = serde_json::from_slice::<Result<String, String>>(&bytes);
            return answer.map_err(|error| error.to_string())?.map(|done| {
                if ask.is_local() {
                    return done;
                }
                let sending = matches!(ask, Ask::Send(_));
                let then = "The mail server learns it within a minute.";
                let failure = " The Mail window tells the user if the mail is refused.";
                format!("{done} {then}{}", if sending { failure } else { "" })
            });
        }
        // The window closed, or it was another agent.
        if let Ok(Some(store)) = Store::open_alone(home.clone(), account.clone())
            && fs::remove_file(&asked).is_ok()
        {
            return alone(&store, ask);
        }
        if start.elapsed() > PATIENCE {
            return Err(match fs::remove_file(&asked) {
                Ok(()) => "The Mail window does not answer. Nothing was done.".into(),
                Err(_) => "The Mail window took it but has not answered: look before asking again.".into(),
            });
        }
        sleep(EVERY / 4);
    }
}

/// With the window closed: nobody else would tell the server.
fn alone(store: &Store, ask: Ask) -> Result<String, String> {
    let (sending, local) = (matches!(ask, Ask::Send(_)), ask.is_local());
    let done = store.grant(ask).map_err(|error| error.to_string())?;
    if local {
        return Ok(done);
    }
    Ok(match store.exchange(!sending) {
        Ok(exchange) if sending && !exchange.refused.is_empty() => {
            return Err("The mail server refused the mail. It is in the drafts of the Mail window.".into());
        }
        Ok(exchange) if sending && exchange.waiting == 0 => "The mail was sent.".into(),
        Ok(exchange) if !sending && exchange.held == 0 => done,
        Ok(_) | Err(_) => format!(
            "{done} But the mail server did not take it yet: it waits, and will be tried again when the user opens the \
             Mail window."
        ),
    })
}
