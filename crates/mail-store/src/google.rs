//! Connecting a Gmail mailbox, through the API of Google.
use crate::{Home, account::NAME, ortie, tools};
use mail_data::{Error, Role};
use serde_json::Value;
use std::{env, fs, path::PathBuf, sync::atomic::AtomicBool};

/// The label that stands for the archives. Gmail has none: archiving there
/// takes a mail out of the inbox, and this program would lose sight of it.
pub const ARCHIVE: &str = "Archive";
/// How far back mails are brought to this computer.
const SINCE: &str = "90d";
const ASKED: &str = "scopes = [\"https://mail.google.com/\"]\nextras.prompt = \"select_account consent\"\n";

/// For tests: the folder of a Google of this computer (`outils/faux-google`).
fn fake() -> Option<PathBuf> {
    env::var_os("MAIL_GOOGLE").map(PathBuf::from)
}

fn write_ortie(home: &Home) -> Result<(), Error> {
    let application = fake().map_or_else(|| home.tools.google.clone(), |folder| folder.join("google.toml"));
    ortie::write_config(home, &application, ASKED)
}

/// How Neverest and Himalaya reach Gmail.
fn server(home: &Home) -> Result<String, Error> {
    let network = fake().map(|folder| fs::read_to_string(folder.join("reseau.toml"))).transpose()?;
    Ok(format!("gmail.auth.token.command = {}\n{}", ortie::token_command(home), network.unwrap_or_default()))
}

/// What Neverest is told of the account, after the place of its store.
pub fn neverest_config(home: &Home) -> Result<String, Error> {
    write_ortie(home)?;
    // Archiving is a move, for which Neverest asks both permissions. The
    // window never asks for a deletion.
    Ok(format!(
        "mail.filter.since = \"{SINCE}\"\n\
         gmail.collection.filter.include = [\"INBOX\", \"SENT\", \"SPAM\", \"TRASH\", \"{ARCHIVE}\"]\n\
         gmail.collection.create = false\ngmail.collection.rename = false\ngmail.collection.delete = false\n\
         gmail.item.create = true\ngmail.item.delete = true\n{}",
        server(home)?
    ))
}

/// Has the person accept in the browser that `open` shows, and tells whose
/// mailbox it is.
pub fn sign_in(home: &Home, open: impl FnOnce(&str), given_up: &AtomicBool) -> Result<String, Error> {
    write_ortie(home)?;
    ortie::sign_in(home, "Google", open, given_up)?;
    whose(home)
}

/// Asks the API of Gmail directly, through Himalaya.
struct Gmail<'a> {
    home: &'a Home,
    config: PathBuf,
}

impl<'a> Gmail<'a> {
    fn open(home: &'a Home) -> Result<Self, Error> {
        let config = home.data.join("serveur.toml");
        fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", server(home)?))?;
        Ok(Self { home, config })
    }

    fn call(&self, arguments: &[&str]) -> Result<Value, Error> {
        let answer = tools::call(&self.home.tools.himalaya, &self.config, &[&["gmail"], arguments].concat())?;
        if answer.code == 0 {
            return Ok(answer.json);
        }
        self.home.log("acces", &answer.reason());
        Err(match answer.json["refusal"]["status"].as_u64() {
            Some(403) => Error::Refused(
                "Google n'a pas donné accès aux mails. Réessaie, et coche l'accès à Gmail s'il est proposé.".into(),
            ),
            Some(_) => Error::Refused("Gmail refuse la demande. Réessaie dans quelques minutes.".into()),
            None => Error::Offline,
        })
    }

    /// The id of the label of the archives, if there is one.
    fn archive(&self) -> Result<Option<String>, Error> {
        let labels = self.call(&["labels", "list"])?;
        let mut labels = labels["labels"].as_array().into_iter().flatten();
        let found = labels.find(|label| label["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(ARCHIVE)));
        Ok(found.and_then(|label| label["id"].as_str()).map(str::to_owned))
    }
}

impl Drop for Gmail<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.config);
    }
}

fn whose(home: &Home) -> Result<String, Error> {
    let gmail = Gmail::open(home)?;
    let profile = gmail.call(&["profile", "get"])?;
    let address = profile["emailAddress"].as_str().ok_or(Error::SignIn)?.to_lowercase();
    if gmail.archive()?.is_none() {
        gmail.call(&["labels", "create", ARCHIVE])?;
    }
    Ok(address)
}

/// Takes the message `id` of Gmail out of the trash, by its labels alone: it
/// stays the same message.
pub fn restore(home: &Home, id: &str, to: Role) -> Result<(), Error> {
    let gmail = Gmail::open(home)?;
    let label = match to {
        Role::Inbox => Some("INBOX".to_owned()),
        Role::Spam => Some("SPAM".to_owned()),
        Role::Archive => gmail.archive()?,
        // Gmail never took these labels off.
        Role::Sent | Role::Drafts | Role::Trash => None,
    };
    let mut arguments = vec!["messages", "modify", id, "--remove-label", "TRASH"];
    if let Some(label) = &label {
        arguments.extend(["--add-label", label]);
    }
    gmail.call(&arguments).map(drop)
}
