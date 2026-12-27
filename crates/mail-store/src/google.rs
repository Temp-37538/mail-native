//! Connecting a Gmail mailbox, by IMAP and SMTP with an app password: the
//! person makes one in their Google account, for this program alone. Google
//! blocks the application of Pimalaya, which it has not verified.
use crate::{
    Home,
    account::NAME,
    tools::{self, Answer, command_line, quoted},
};
use mail_data::Error;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, env, fs, path::PathBuf, time::Duration};

/// The label that stands for the archives. Gmail has none: archiving there
/// takes a mail out of the inbox, and this program would lose sight of it.
const ARCHIVE: &str = "Archive";
const SERVERS: &str = "imap.server = \"imaps://imap.gmail.com:993\"\nsmtp.server = \"smtps://smtp.gmail.com:465\"\n";
/// How long an app password is. Google shows it in four groups.
const LENGTH: usize = 16;
/// What tells whether a folder changed: a mail that comes moves the second, one
/// that leaves the first, and any other change the last.
const MARKS: [&str; 4] = ["MESSAGES", "UIDNEXT", "UIDVALIDITY", "HIGHESTMODSEQ"];
/// The longest their question may take. Past it, the exchange goes on without.
const ANSWER: Duration = Duration::from_secs(10);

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
        "imap.collection.filter.{filter}\n\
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

/// The name Gmail knows a folder of the store by.
fn named(folder: &str) -> &str {
    folder.strip_prefix(NAME).and_then(|name| name.strip_prefix("/imap/")).unwrap_or(folder)
}

/// Has Himalaya ask one thing of Gmail, about `kind` in the logs. A refusal is
/// an answer too.
fn ask(home: &Home, address: &str, kind: &str, arguments: &[&str]) -> Result<Answer, Error> {
    let config = home.data.join("serveur.toml");
    fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", servers(home, address)?))?;
    let answer = tools::call(&home.tools.himalaya, &config, arguments);
    let _ = fs::remove_file(config);
    let answer = answer?;
    if answer.json["status"].is_string() {
        return Ok(answer);
    }
    let reason = answer.reason();
    home.log(kind, &reason);
    Err(if is_refused(&reason) { Error::SignIn } else { Error::Offline })
}

/// What tells whether the numbers of a folder still name the same mails: a
/// label removed and made again numbers them anew.
pub fn numbering(home: &Home, address: &str, folder: &str) -> Result<Option<u64>, Error> {
    Ok(ask(home, address, "drapeaux", &["imap", "select", named(folder)])?.json["uidValidity"].as_u64())
}

/// Puts a flag on mails of a folder, or takes it off. Answers whether Gmail
/// says so of each: it passes over in silence one that is no longer there.
pub fn flag(home: &Home, address: &str, folder: &str, flag: &str, on: bool, uids: &[&str]) -> Result<bool, Error> {
    let action = if on { "add" } else { "remove" };
    let (folder, list) = (named(folder), uids.join(","));
    let store = ["imap", "store", "-m", folder, "--action", action, "-f", flag, &list];
    let answer = ask(home, address, "drapeaux", &store)?;
    let mails = answer.json["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is_done = |uid: &&str| {
        let mail = mails.iter().find(|mail| mail["uid"].as_u64().is_some_and(|number| number.to_string() == **uid));
        let flags = mail.and_then(|mail| mail["flags"].as_array());
        flags.is_some_and(|flags| flags.iter().any(|one| one == flag) == on)
    };
    Ok(answer.json["status"] == "OK" && uids.iter().all(is_done))
}

/// Moves mails from a folder to another by their numbers, as one command of
/// Gmail: they stay the same mails. One already gone is passed over. Answers
/// whether Gmail took it. The folders are named as in the store.
pub fn relocate(home: &Home, address: &str, from: &str, to: &str, uids: &[String]) -> Result<bool, Error> {
    let relocate = ["imap", "move", "-m", named(from), &uids.join(","), named(to)];
    let answer = ask(home, address, "deplacement", &relocate)?;
    let is_moved = answer.json["status"] == "OK";
    if !is_moved {
        home.log("deplacement", answer.json["text"].as_str().unwrap_or_default());
    }
    Ok(is_moved)
}

/// What Gmail says of each folder, in one question: the same twice, nothing
/// changed there between. Nothing when the answer is late or not clear.
pub fn marks(home: &Home, address: &str) -> Option<BTreeMap<String, String>> {
    let config = home.data.join("serveur.toml");
    fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", servers(home, address).ok()?)).ok()?;
    let question = format!("a LIST \"\" \"*\" RETURN (STATUS ({}))", MARKS.join(" "));
    let mut command = tools::command(&home.tools.himalaya, &config, &["imap", "raw", "--json"]);
    command.args(["--", &question]);
    let output = tools::output_within(command, ANSWER);
    let _ = fs::remove_file(config);
    let printed = output.as_ref().ok().filter(|output| output.status.success());
    let marks = printed.and_then(|output| marks_in(&String::from_utf8_lossy(&output.stdout)));
    if marks.is_none() {
        home.log("veille", &output.map_or_else(|error| error.to_string(), |output| Answer::new(&output).reason()));
    }
    marks
}

/// The marks of the folders, by their names as IMAP writes them. Nothing unless
/// each folder that holds mails has all of its own.
fn marks_in(printed: &str) -> Option<BTreeMap<String, String>> {
    let (mut folders, mut marks) = (Vec::new(), BTreeMap::new());
    let bare = |name: &str| name.trim_matches('"').to_owned();
    for line in printed.lines() {
        let line: Value = serde_json::from_str(line).ok()?;
        if line["completions"].is_array() {
            continue;
        }
        let text = line["text"].as_str();
        match line["kind"].as_str()? {
            "LIST" => {
                let (attributes, name) = text?.split_once(") ")?;
                let (_, name) = name.split_once(' ')?;
                if !attributes.to_lowercase().contains("\\noselect") {
                    folders.push(bare(name));
                }
            }
            "STATUS" => {
                let (name, values) = text?.trim_end().strip_suffix(')')?.rsplit_once(" (")?;
                let words: Vec<&str> = values.split(' ').collect();
                let (pairs, _) = words.as_chunks::<2>();
                let value = |mark: &str| pairs.iter().find(|pair| pair[0] == mark)?[1].parse().ok();
                // At zero, the server does not count the changes.
                if MARKS.iter().any(|mark| value(mark).is_none()) || value("HIGHESTMODSEQ") == Some(0u64) {
                    return None;
                }
                marks.insert(bare(name), values.to_owned());
            }
            _ => {}
        }
    }
    let all = !folders.is_empty() && folders.iter().all(|name| marks.contains_key(name));
    all.then_some(marks)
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
    fn the_marks_are_taken_when_each_folder_has_all_of_them() {
        let printed = |lines: &[(&str, &str)]| {
            let lines = lines.iter().map(|(kind, text)| serde_json::json!({ "kind": kind, "text": text }).to_string());
            let end = r#"{"completions":[{"tag":"a","status":"OK"}]}"#.to_owned();
            marks_in(&lines.chain([end]).collect::<Vec<_>>().join("\n"))
        };
        let gmail = ("LIST", r#"(\HasChildren \Noselect) "/" "[Gmail]""#);
        let label = ("LIST", r#"(\HasNoChildren) "/" "Reçus (2026)""#);
        let status = |values: &str| format!(r#""Reçus (2026)" ({values})"#);
        let whole = "MESSAGES 7 UIDNEXT 8 UIDVALIDITY 1 HIGHESTMODSEQ 11";
        let marks = printed(&[gmail, label, ("STATUS", &status(whole))]).unwrap();
        assert_eq!(marks, BTreeMap::from([("Reçus (2026)".to_owned(), whole.to_owned())]));
        for values in ["MESSAGES 7 UIDNEXT 8 UIDVALIDITY 1", &whole.replace("11", "0"), &whole.replace("7", "x"), ""] {
            assert_eq!(printed(&[gmail, label, ("STATUS", &status(values))]), None, "{values}");
        }
        assert_eq!(printed(&[gmail, label]), None);
        assert_eq!(printed(&[]), None);
        assert_eq!(marks_in("undecoded"), None);
    }

    #[test]
    fn a_busy_google_is_not_a_wrong_password() {
        assert!(is_refused("IMAP AUTHENTICATE PLAIN failed: NO Invalid credentials (Failure)"));
        assert!(is_refused("SMTP AUTH PLAIN failed: rejected 535 5.7.8 Username and Password not accepted."));
        assert!(!is_refused("IMAP AUTHENTICATE PLAIN failed: NO Too many simultaneous connections. (Failure)"));
        assert_eq!(refusal("Connection refused (os error 111)"), Error::Offline);
    }
}
