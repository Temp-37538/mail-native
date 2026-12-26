//! What an agent asks to change, once the person allowed it.
//!
//! The drafts and the moves of a mailbox are in the hands of one program at a
//! time, which holds its lock. With the window open, the server of the agents
//! leaves its asks in a folder and the window does them; otherwise it does them
//! itself. Either way [`Store::grant`] looks at the rights first.
use crate::{Account, Home, Right, Rights, Sending, Store, agents, store::recipients, told};
use chrono::Utc;
use mail_data::{Change, Draft, Error, Exchange, Mailbox, Role};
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
/// How long it waits for the mails that the window receives.
const RECEPTION: Duration = Duration::from_secs(90);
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
    /// Asks the server for the new mails now.
    Receive,
}

impl Ask {
    fn right(&self) -> Right {
        match self {
            Self::Draft(_) | Self::Discard { .. } => Right::Draft,
            Self::Send(_) => Right::Send,
            Self::Sort { .. } => Right::Sort,
            Self::Receive => Right::Read,
        }
    }
}

/// What was done, for the agent.
#[derive(Debug, Serialize, Deserialize)]
struct Done {
    told: String,
    /// Whether the mail server has to learn it.
    leaves: bool,
}

impl Done {
    fn here(told: impl Into<String>) -> Self {
        Self { told: told.into(), leaves: false }
    }

    fn leaving(told: impl Into<String>) -> Self {
        Self { told: told.into(), leaves: true }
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
    fn grant(&self, ask: Ask) -> Result<Done, Error> {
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
            Ok(Draft { to, subject, body, answers, ..Draft::default() })
        };
        match ask {
            Ask::Draft(written) => {
                let id = self.save_of_agent(draft(written)?)?;
                Ok(Done::here(format!(
                    "Enregistré sous {id} dans les brouillons de la fenêtre Mail. Rien n'est parti : c'est \
                     l'utilisateur qui l'enverra, ou pas."
                )))
            }
            Ask::Discard { draft } => match self.drop_of_agent(&draft) {
                Ok(()) => Ok(Done::here("Le brouillon est supprimé.")),
                Err(Error::Missing) => Err(Error::Refused(
                    "Aucun brouillon d'agent n'a cet id. Ceux que l'utilisateur a écrits, corrigés ou envoyés sont à \
                     lui : lui seul peut les supprimer."
                        .into(),
                )),
                Err(error) => Err(error),
            },
            Ask::Send(written) if rights.sending(&address) == Sending::Direct => {
                self.send_of_agent(draft(written)?)?;
                Ok(Done::leaving("Le mail part."))
            }
            Ask::Send(written) => {
                let id = self.request(draft(written)?)?;
                Ok(Done::here(format!(
                    "Rien n'est parti : ce mail attend la validation de l'utilisateur ({id}). Dis-lui de le relire dans \
                     la fenêtre Mail, où lui seul peut l'envoyer ou le refuser. `envois` (send_list) dit ce qu'il \
                     devient. Ne le demande pas une deuxième fois."
                )))
            }
            Ask::Receive => {
                self.want();
                Ok(Done::here(""))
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
                Ok(Done::leaving(format!("C'est fait. Le mail est dans le dossier « {folder} ».")))
            }
        }
    }
}

pub fn refusal(right: Right, address: &str) -> String {
    format!(
        "L'utilisateur ne permet pas ça pour {address}. Lui seul le peut, dans la fenêtre Mail : Réglages, IA, « {} ». \
         Dis-le-lui, sans chercher un autre moyen.",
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
        let answer =
            ask.map_or_else(|| Err("Demande illisible.".into()), |ask| store.grant(ask).map_err(|e| e.to_string()));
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
    let told = |error: std::io::Error| format!("Ce PC refuse : {error}");
    if let Some(store) = Store::open_alone(home.clone(), account.clone()).map_err(|error| error.to_string())? {
        return alone(&store, ask);
    }
    fs::create_dir_all(folder(home)).map_err(told)?;
    let began = Utc::now();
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
            let answer = serde_json::from_slice::<Result<Done, String>>(&bytes);
            let answer = answer.map_err(|error| error.to_string())?;
            if matches!((&ask, &answer), (Ask::Receive, Ok(_))) {
                return received(home, began);
            }
            return answer.map(|Done { told: done, leaves }| {
                if !leaves {
                    return done;
                }
                let sending = matches!(ask, Ask::Send(_));
                let then = "Le serveur le saura dans la minute.";
                let failure = " S'il le refuse, la fenêtre Mail le dira à l'utilisateur.";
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
                Ok(()) => "La fenêtre Mail ne répond pas. Rien n'a été fait.".into(),
                Err(_) => {
                    "La fenêtre Mail a pris la demande sans répondre : regarde ce qu'il en est avant de redemander."
                        .into()
                }
            });
        }
        sleep(EVERY / 4);
    }
}

/// Waits for the window to receive all that was there `since` then.
fn received(home: &Home, since: chrono::DateTime<Utc>) -> Result<String, String> {
    let start = Instant::now();
    while start.elapsed() < RECEPTION {
        if let Some(outcome) = agents::outcome(home, since) {
            return outcome.map(done);
        }
        sleep(EVERY / 4);
    }
    Err("La relève n'est pas finie : il y a beaucoup de mails à recevoir. Ils arrivent, redemande dans un moment."
        .into())
}

fn done(began: chrono::DateTime<Utc>) -> String {
    format!("mails relevés {}.", told::when(began))
}

/// With the window closed: nobody else would tell the server.
fn alone(store: &Store, ask: Ask) -> Result<String, String> {
    let (receiving, began) = (matches!(ask, Ask::Receive), Utc::now());
    let sending = matches!(ask, Ask::Send(_));
    let Done { told: done, leaves } = store.grant(ask).map_err(|error| error.to_string())?;
    if receiving {
        return store.exchange(true).map(|_| self::done(began)).map_err(|error| error.to_string());
    }
    if !leaves {
        return Ok(done);
    }
    let told = if sending { Ok(false) } else { store.tell_flags_alone() };
    Ok(match told.and_then(|told| if told { Ok(Exchange::default()) } else { store.exchange(!sending) }) {
        Ok(exchange) if sending && !exchange.refused.is_empty() => {
            return Err("Le serveur a refusé le mail. Il est dans les brouillons de la fenêtre Mail.".into());
        }
        Ok(exchange) if sending && exchange.waiting == 0 => "Le mail est envoyé.".into(),
        Ok(exchange) if !sending && exchange.held == 0 => done,
        Ok(_) | Err(_) => format!(
            "{done} Mais le serveur ne l'a pas encore pris : il attend, et repartira quand l'utilisateur ouvrira la \
             fenêtre Mail."
        ),
    })
}
