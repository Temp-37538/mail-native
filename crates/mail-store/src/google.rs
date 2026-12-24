//! Connecting a Gmail mailbox. Ortie does it as Google asks: the person
//! accepts in their own browser, and only a token comes back, for the vault.
use crate::{
    Home,
    account::{NAME, SECRET},
    tools::{self, command_line},
};
use mail_data::Error;
use serde_json::Value;
use std::{
    env, fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    thread::sleep,
    time::Duration,
};

/// The label that stands for the archives. Gmail has none: archiving there
/// takes a mail out of the inbox, and this program would lose sight of it.
pub const ARCHIVE: &str = "Archive";
/// How far back mails are brought to this computer.
const SINCE: &str = "90d";
const WAIT: Duration = Duration::from_millis(200);

/// For tests: the folder of a Google of this computer (`outils/faux-google`).
fn fake() -> Option<PathBuf> {
    env::var_os("MAIL_GOOGLE").map(PathBuf::from)
}

/// Writes what Ortie reads: the application Google knows, and the vault.
fn write_ortie(home: &Home) -> Result<(), Error> {
    let application = fake().map_or_else(|| home.tools.google.clone(), |folder| folder.join("google.toml"));
    let application = fs::read_to_string(application)?;
    let known = application.lines().filter(|line| !line.starts_with('[') && !line.starts_with("default"));
    let config = format!(
        "[accounts.{NAME}]\ndefault = true\n{}\nscopes = [\"https://mail.google.com/\"]\n\
         extras.prompt = \"select_account consent\"\nstorage.read.command = {}\nstorage.write.command = {}\n",
        known.collect::<Vec<_>>().join("\n"),
        command_line(&home.tools.vault("lire", SECRET)),
        command_line(&home.tools.vault("ecrire", SECRET)),
    );
    Ok(fs::write(home.ortie_config(), config)?)
}

/// How Neverest and Himalaya reach Gmail.
fn server(home: &Home) -> Result<String, Error> {
    let (ortie, config) = (home.tools.ortie.to_string_lossy(), home.ortie_config());
    let words = [&*ortie, "token", "show", "-c", &*config.to_string_lossy()].map(str::to_owned);
    let network = fake().map(|folder| fs::read_to_string(folder.join("reseau.toml"))).transpose()?;
    Ok(format!("gmail.auth.token.command = {}\n{}", command_line(&words), network.unwrap_or_default()))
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
/// mailbox it is. `given_up` ends the wait.
pub fn sign_in(home: &Home, open: impl FnOnce(&str), given_up: &AtomicBool) -> Result<String, Error> {
    write_ortie(home)?;
    // The person read what this gives access to above the button they pressed.
    let request = tools::call(&home.tools.ortie, &home.ortie_config(), &["auth", "get", "--agree-data-use"])?;
    let Some(page) = request.json["authorizationUri"].as_str().filter(|_| request.code == 0) else {
        home.log("google", &request.reason());
        return Err(Error::Refused("La connexion à Google n'a pas pu commencer.".into()));
    };
    let listen = tools::command(&home.tools.ortie, &home.ortie_config(), &["auth", "listen", "--handoff", "-"]);
    let mut wait = tools::Waiting::start(listen, &request.json.to_string())?;
    open(page);
    let answer = loop {
        if let Some(answer) = wait.answer()? {
            break answer;
        }
        if given_up.load(Ordering::Relaxed) {
            return Err(Error::Refused("Connexion abandonnée.".into()));
        }
        sleep(WAIT);
    };
    if answer.code != 0 {
        home.log("google", &answer.reason());
        return Err(Error::Refused("Google n'a pas donné l'accès. Réessaie, et accepte sur la page de Google.".into()));
    }
    whose(home)
}

fn whose(home: &Home) -> Result<String, Error> {
    let config = home.data.join("serveur.toml");
    fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", server(home)?))?;
    let gmail = |arguments: &[&str]| -> Result<Value, Error> {
        let answer = tools::call(&home.tools.himalaya, &config, &[&["gmail"], arguments].concat())?;
        if answer.code == 0 {
            return Ok(answer.json);
        }
        home.log("google", &answer.reason());
        Err(match answer.json["refusal"]["status"].as_u64() {
            Some(403) => Error::Refused(
                "Google n'a pas donné accès aux mails. Réessaie, et coche l'accès à Gmail s'il est proposé.".into(),
            ),
            Some(_) => Error::Refused("Gmail refuse la connexion. Réessaie dans quelques minutes.".into()),
            None => Error::Offline,
        })
    };
    let outcome = (|| {
        let profile = gmail(&["profile", "get"])?;
        let address = profile["emailAddress"].as_str().ok_or(Error::SignIn)?.to_lowercase();
        let labels = gmail(&["labels", "list"])?;
        let mut labels = labels["labels"].as_array().into_iter().flatten();
        if !labels.any(|label| label["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(ARCHIVE))) {
            gmail(&["labels", "create", ARCHIVE])?;
        }
        Ok(address)
    })();
    let _ = fs::remove_file(config);
    outcome
}

/// Why no token could be had: Google took the access back, or cannot be
/// reached.
pub fn refusal(home: &Home) -> Error {
    match tools::call(&home.tools.ortie, &home.ortie_config(), &["token", "show"]) {
        Ok(answer) if answer.json["code"] == "grant-invalid" => Error::SignIn,
        _ => Error::Offline,
    }
}

/// Gives the access back to Google. Without internet it stays in the list of
/// the Google account, with no key left to use it.
pub fn revoke(home: &Home) {
    if home.ortie_config().exists()
        && let Ok(answer) = tools::call(&home.tools.ortie, &home.ortie_config(), &["token", "revoke"])
        && answer.code != 0
    {
        home.log("google", &answer.reason());
    }
}
