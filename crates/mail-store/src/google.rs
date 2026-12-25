//! Connecting a Gmail mailbox, by IMAP and SMTP with an app password: the
//! person makes one in their Google account, for this program alone. Google
//! blocks the application of Pimalaya, which it has not verified.
use crate::{
    Home,
    account::NAME,
    tools::{self, command_line, quoted},
};
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};

/// The label that stands for the archives. Gmail has none: archiving there
/// takes a mail out of the inbox, and this program would lose sight of it.
const ARCHIVE: &str = "Archive";
/// How far back mails are brought to this computer.
const SINCE: &str = "90d";
const SERVERS: &str = "imap.server = \"imaps://imap.gmail.com:993\"\nsmtp.server = \"smtps://smtp.gmail.com:465\"\n";
/// How long an app password is. Google shows it in four groups.
const LENGTH: usize = 16;

/// For tests: the folder of a Gmail of this computer (`outils/faux-google`).
fn fake() -> Option<PathBuf> {
    env::var_os("MAIL_GOOGLE").map(PathBuf::from)
}

/// The app password as Google takes it. Anything else, first of all the
/// password of the account itself, is refused before it is kept or sent.
pub fn app_password(typed: &str) -> Result<String, Error> {
    let password: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if password.len() == LENGTH && password.chars().all(|c| c.is_ascii_alphabetic()) {
        return Ok(password.to_lowercase());
    }
    Err(Error::Refused(
        "Ce n'est pas un mot de passe d'application : il a 16 lettres, sans chiffre. Ce n'est pas ton mot de passe \
         Google habituel."
            .into(),
    ))
}

fn servers(home: &Home, address: &str) -> Result<String, Error> {
    let servers = fake().map(|folder| fs::read_to_string(folder.join("reseau.toml"))).transpose()?;
    let (address, password) = (quoted(address), command_line(&home.tools.vault("lire", &home.secret())));
    Ok(format!(
        "{}imap.sasl.plain.username = {address}\nimap.sasl.plain.password.command = {password}\n\
         smtp.sasl.plain.username = {address}\nsmtp.sasl.plain.password.command = {password}\n",
        servers.as_deref().unwrap_or(SERVERS),
    ))
}

/// The folders of a mailbox, as Google names them in the language of the person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    /// Those everyone has, and the archives.
    folders: Vec<String>,
    /// Those that stay there: « Tous les messages » repeats all the others.
    /// The rest is brought here, with the labels made later. Empty for an
    /// account connected before labels were.
    #[serde(default)]
    left_out: Vec<String>,
}

impl Folders {
    pub fn knows_labels(&self) -> bool {
        !self.left_out.is_empty()
    }

    pub fn leaves_out(&self, name: &str) -> bool {
        self.left_out.iter().any(|one| one == name)
    }
}

/// What Neverest is told of the account, after the place of its store.
pub fn neverest_config(home: &Home, address: &str, folders: &Folders) -> Result<String, Error> {
    let filter = match folders.knows_labels() {
        true => format!("exclude = {}", command_line(&folders.left_out)),
        false => format!("include = {}", command_line(&folders.folders)),
    };
    // Neither additions nor deletions: see `moves`.
    Ok(format!(
        "mail.filter.since = \"{SINCE}\"\n\
         imap.collection.filter.{filter}\n\
         imap.collection.create = false\nimap.collection.rename = false\nimap.collection.delete = false\n\
         imap.item.create = false\nimap.item.delete = false\n{}",
        servers(home, address)?
    ))
}

/// Tries the mailbox with the password of the vault. Answers its folders.
pub fn sign_in(home: &Home, address: &str) -> Result<Folders, Error> {
    let config = home.data.join("serveur.toml");
    let outcome = (|| {
        let servers = servers(home, address)?;
        fs::write(
            &config,
            format!("[accounts.{NAME}]\nstore.root = {}\n{servers}", quoted(home.store().to_string_lossy())),
        )?;
        let answer = tools::call(&home.tools.neverest, &config, &["account", "check"])?;
        let mailbox = &answer.json["accounts"][0]["backends"][0];
        if let Some(reason) = mailbox["error"].as_str().or(mailbox["smtp"]["error"].as_str()) {
            home.log("acces", reason);
            return Err(refusal(reason));
        }
        if mailbox["ok"] != true {
            home.log("acces", &answer.reason());
            return Err(Error::Offline);
        }
        let Folders { mut folders, mut left_out } = Folders::default();
        let mut archive = None;
        for folder in mailbox["collections"].as_array().into_iter().flatten() {
            let Some(id) = folder["id"].as_str() else { continue };
            if matches!(folder["role"].as_str(), Some("inbox" | "sent" | "junk" | "trash")) {
                folders.push(id.to_owned());
            } else if id.eq_ignore_ascii_case(ARCHIVE) {
                archive = Some(id.to_owned());
            } else if folder["role"].is_string() || id.starts_with("[Gmail]/") || id.starts_with("[Google Mail]/") {
                left_out.push(id.to_owned());
            }
        }
        if archive.is_none() {
            fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{servers}"))?;
            let made = tools::call(&home.tools.himalaya, &config, &["mailbox", "create", ARCHIVE])?;
            // Without it, all but archiving works.
            match made.code {
                0 => archive = Some(ARCHIVE.to_owned()),
                _ => home.log("acces", &made.reason()),
            }
        }
        folders.extend(archive);
        Ok(Folders { folders, left_out })
    })();
    let _ = fs::remove_file(config);
    outcome
}

/// Moves mails from a folder to another by their numbers, as one command of
/// Gmail: they stay the same mails. One already gone is passed over. Answers
/// whether Gmail took it. The folders are named as in the store.
pub fn relocate(home: &Home, address: &str, from: &str, to: &str, uids: &[String]) -> Result<bool, Error> {
    let source = format!("{NAME}/imap/");
    let [from, to] = [from, to].map(|folder| folder.strip_prefix(&source).unwrap_or(folder));
    let config = home.data.join("serveur.toml");
    fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", servers(home, address)?))?;
    let answer = tools::call(&home.tools.himalaya, &config, &["imap", "move", "-m", from, &uids.join(","), to]);
    let _ = fs::remove_file(config);
    let answer = answer?;
    match answer.json["status"].as_str() {
        Some("OK") => Ok(true),
        Some(_) => {
            home.log("deplacement", answer.json["text"].as_str().unwrap_or_default());
            Ok(false)
        }
        None => {
            let reason = answer.reason();
            home.log("deplacement", &reason);
            Err(if is_refused(&reason) { Error::SignIn } else { Error::Offline })
        }
    }
}

/// Whether Google said no to the password, rather than being out of reach or
/// asked too much, which passes.
pub fn is_refused(reason: &str) -> bool {
    let reason = reason.to_lowercase();
    ["invalid credentials", "application-specific password", "password not accepted"]
        .iter()
        .any(|no| reason.contains(no))
}

/// Why the mailbox did not open.
fn refusal(reason: &str) -> Error {
    if is_refused(reason) {
        return Error::Refused(
            "Google refuse ce mot de passe. Vérifie l'adresse et recopie bien les 16 lettres. Un mot de passe \
             d'application ne marche plus si tu as changé celui de ton compte : crées-en un autre."
                .into(),
        );
    }
    if reason.to_lowercase().contains("web login required") {
        return Error::Refused(
            "Google veut vérifier que c'est bien toi. Ouvre gmail.com dans ton navigateur, puis réessaie.".into(),
        );
    }
    Error::Offline
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_app_password_is_taken() {
        assert_eq!(app_password(" abcd efgh\u{a0}ijkl mnop\n").unwrap(), "abcdefghijklmnop");
        for typed in ["", "abcd efgh ijkl", "MonMotDePasse123", "abcd efgh ijkl mno1", "motdepassebeaucouptroplong"] {
            assert!(matches!(app_password(typed), Err(Error::Refused(_))), "{typed}");
        }
    }

    #[test]
    fn a_busy_google_is_not_a_wrong_password() {
        assert!(is_refused("IMAP AUTHENTICATE PLAIN failed: NO Invalid credentials (Failure)"));
        assert!(is_refused("SMTP AUTH PLAIN failed: rejected 535 5.7.8 Username and Password not accepted."));
        assert!(!is_refused("IMAP AUTHENTICATE PLAIN failed: NO Too many simultaneous connections. (Failure)"));
        assert_eq!(refusal("Connection refused (os error 111)"), Error::Offline);
    }
}
