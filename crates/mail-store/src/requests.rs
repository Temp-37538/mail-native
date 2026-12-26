//! The mails that agents ask to send, where the person wants to see them
//! first. They wait here, out of the drafts and of the queue of Neverest: only
//! the window takes them from here, once the person said so.
use mail_data::{Draft, Error, MailId, Request};
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::PathBuf};

pub const FILE: &str = "envois-agents.json";
/// How many may wait for the person: past this, an agent has lost its way.
const MOST: usize = 20;
/// How many of those answered are kept, for the agents to know.
const KEPT: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The person has not answered.
    Attente,
    /// They accepted: it is leaving.
    Accepte,
    Envoye,
    Refuse,
    /// The server took it from nobody: it is a draft.
    Echec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct One {
    pub id: String,
    pub to: String,
    pub subject: String,
    /// Forgotten once the person answered.
    pub body: String,
    answers: Option<String>,
    /// Epoch seconds.
    pub date: i64,
    pub state: State,
}

pub struct Requests {
    file: PathBuf,
    all: Vec<One>,
    /// The number of the account.
    account: u32,
}

impl Requests {
    pub fn open(file: PathBuf, account: u32) -> Result<Self, Error> {
        let mut requests = Self { file, all: Vec::new(), account };
        requests.read_again()?;
        Ok(requests)
    }

    /// Takes what another program may have written since.
    pub fn read_again(&mut self) -> Result<(), Error> {
        self.all = match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            // Held for a moment: taken as empty, the next save would erase it.
            Err(error) => return Err(error.into()),
        };
        Ok(())
    }

    pub fn all(&self) -> &[One] {
        &self.all
    }

    /// Whole or not at all: a cut leaves the previous file.
    fn write(&self) -> Result<(), Error> {
        let bytes = serde_json::to_vec_pretty(&self.all).map_err(|error| Error::Storage(error.to_string()))?;
        let partial = self.file.with_extension("partiel");
        fs::write(&partial, bytes)?;
        Ok(fs::rename(&partial, &self.file)?)
    }

    /// Has a mail wait for the person. Answers its id, never given twice.
    pub fn add(&mut self, draft: Draft, now: jiff::Timestamp) -> Result<String, Error> {
        if self.waiting().len() >= MOST {
            return Err(Error::Refused(format!(
                "{MOST} mails attendent déjà la validation de l'utilisateur. Rien n'a été ajouté."
            )));
        }
        let mut number = now.as_millisecond();
        let mut id = format!("envoi-{number}");
        while self.all.iter().any(|one| one.id == id) {
            number += 1;
            id = format!("envoi-{number}");
        }
        // An agent writes to those it names there alone.
        let Draft { to, subject, body, answers, .. } = draft;
        let answers = answers.map(|mail| mail.local);
        self.all.push(One { id: id.clone(), to, subject, body, answers, date: now.as_second(), state: State::Attente });
        let mut extra = self.all.iter().filter(|one| one.state != State::Attente).count().saturating_sub(KEPT);
        self.all.retain(|one| {
            let goes = extra > 0 && !matches!(one.state, State::Attente | State::Accepte);
            extra -= usize::from(goes);
            !goes
        });
        self.write()?;
        Ok(id)
    }

    pub fn waiting(&self) -> Vec<Request> {
        let id = |local: &String| MailId { account: self.account, local: local.clone() };
        let waiting = self.all.iter().filter(|one| one.state == State::Attente);
        let told = waiting.map(|one| Request {
            id: id(&one.id),
            draft: Draft {
                to: one.to.clone(),
                subject: one.subject.clone(),
                body: one.body.clone(),
                answers: one.answers.as_ref().map(id),
                ..Draft::default()
            },
            date: one.date,
        });
        told.collect()
    }

    /// Notes what becomes of a mail that was in the state `from`.
    pub fn mark(&mut self, id: &str, from: State, state: State) -> Result<(), Error> {
        let one = self.all.iter_mut().find(|one| one.id == id && one.state == from).ok_or_else(answered)?;
        one.state = state;
        if !matches!(state, State::Attente | State::Accepte) {
            one.body.clear();
        }
        self.write()
    }
}

fn answered() -> Error {
    Error::Refused("Ce mail a déjà eu ta réponse.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;

    #[test]
    fn a_mail_is_answered_once_and_its_text_forgotten() {
        let file = std::env::temp_dir().join(format!("mail-envois-{}.json", std::process::id()));
        let draft = || Draft { to: "a@b.example".into(), body: "Voici".into(), ..Draft::default() };
        let mut requests = Requests::open(file.clone(), 1).unwrap();
        let ids = [(); 2].map(|()| requests.add(draft(), Timestamp::UNIX_EPOCH).unwrap());
        assert_ne!(ids[0], ids[1]);

        let mut requests = Requests::open(file.clone(), 1).unwrap();
        assert_eq!((requests.waiting().len(), requests.waiting()[0].draft.clone()), (2, draft()));
        requests.mark(&ids[0], State::Attente, State::Refuse).unwrap();
        assert!(requests.mark(&ids[0], State::Attente, State::Accepte).is_err(), "refusé, il ne part plus");
        assert_eq!((requests.waiting().len(), &*requests.all()[0].body), (1, ""));

        for _ in 1..MOST {
            requests.add(draft(), Timestamp::UNIX_EPOCH).unwrap();
        }
        assert!(matches!(requests.add(draft(), Timestamp::UNIX_EPOCH), Err(Error::Refused(_))));
        for one in requests.waiting() {
            requests.mark(&one.id.local, State::Attente, State::Refuse).unwrap();
        }
        for _ in 0..MOST {
            let id = requests.add(draft(), Timestamp::UNIX_EPOCH).unwrap();
            requests.mark(&id, State::Attente, State::Envoye).unwrap();
        }
        assert!(requests.all().len() <= KEPT + 1);
        fs::remove_file(file).unwrap();
    }
}
