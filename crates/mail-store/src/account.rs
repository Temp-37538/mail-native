//! The account of the window: who it is, its servers, and the configuration
//! of the programs, written again at each start.
use crate::{
    Home, Period, erase_folder, google, microsoft, ortie,
    tools::{self, command_line, quoted},
    vault,
};
use mail_data::{Error, Service, text::is_address};
use serde::{Deserialize, Serialize};
use std::{fs, sync::atomic::AtomicBool};

/// The name of an account in its own configurations and in its store.
pub const NAME: &str = "compte";
pub const FILE: &str = "compte.json";

/// How a server takes the password. Not all of them say which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mechanism {
    Plain,
    Login,
}

/// How the mailbox is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Access {
    /// By an app password.
    Gmail(google::Folders),
    Outlook,
    /// By a password, for the trials: no screen asks for one.
    Servers {
        imap: String,
        smtp: String,
        mechanism: Mechanism,
        /// Whether the server files what is sent by itself.
        files_sent: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub address: String,
    access: Access,
    /// Whether the service said, on connecting, that this mailbox may not send.
    #[serde(skip)]
    pub blocked: bool,
}

impl Account {
    /// The account of this address, with the servers its domain is known for.
    pub(crate) fn known(address: &str) -> Result<Self, Error> {
        let (imap, smtp, files_sent) = match (std::env::var("MAIL_SERVEURS"), address.rsplit('@').next()) {
            // A server of this computer, as « imap://… smtp://… ».
            (Ok(servers), _) => {
                let (imap, smtp) = servers.split_once(' ').unwrap_or_default();
                (imap.to_owned(), smtp.to_owned(), false)
            }
            (_, Some("agentmail.to")) => {
                ("imaps://imap.agentmail.to:993".into(), "smtps://smtp.agentmail.to:465".into(), true)
            }
            _ => return Err(Error::Refused("Ce service de mail n'est pas connu.".into())),
        };
        let access = Access::Servers { imap, smtp, mechanism: Mechanism::Plain, files_sent };
        Ok(Self { address: address.to_owned(), access, blocked: false })
    }

    /// The account of an earlier start.
    pub fn saved(home: &Home) -> Option<Self> {
        serde_json::from_slice(&fs::read(home.data.join(FILE)).ok()?).ok()
    }

    /// Asks the server whether it takes this address and this key. The key
    /// goes to the vault, and leaves it if the server refuses it.
    pub fn connect(home: &Home, address: &str, key: &str) -> Result<Self, Error> {
        let (address, key) = (address.trim().to_lowercase(), key.trim());
        if !is_address(&address) {
            return Err(Error::Refused("Cette adresse mail n'est pas complète.".into()));
        }
        if key.is_empty() {
            return Err(Error::Refused("Il manque la clé.".into()));
        }
        let mut account = Self::known(&address)?;
        with_access(home, || {
            vault::keep(&home.secret(), key.as_bytes())?;
            let outcome = account.try_servers(home).and_then(|()| account.save(home));
            let _ = fs::remove_file(home.data.join("serveur.toml"));
            outcome.map(|()| account)
        })
    }

    /// Connects the Gmail mailbox of this address with an app password, which
    /// goes to the vault, and leaves it if Google refuses it.
    pub fn connect_google(home: &Home, address: &str, password: &str) -> Result<Self, Error> {
        let address = address.trim().to_lowercase();
        if !is_address(&address) {
            return Err(Error::Refused("Cette adresse mail n'est pas complète.".into()));
        }
        let password = google::app_password(password)?;
        with_access(home, || {
            vault::keep(&home.secret(), password.as_bytes())?;
            let folders = google::sign_in(home, &address)?;
            let account = Self { address, access: Access::Gmail(folders), blocked: false };
            account.save(home).map(|()| account)
        })
    }

    /// Connects the Outlook mailbox of this address, in the browser that `open`
    /// shows. What is here of the same mailbox is kept.
    pub fn connect_outlook(
        home: &Home,
        address: &str,
        open: impl FnOnce(&str),
        given_up: &AtomicBool,
    ) -> Result<Self, Error> {
        let address = address.trim().to_lowercase();
        if !is_address(&address) {
            return Err(Error::Refused("Cette adresse mail n'est pas complète.".into()));
        }
        with_access(home, || {
            let sends = microsoft::sign_in(home, &address, open, given_up)?;
            let account = Self { address, access: Access::Outlook, blocked: !sends };
            account.save(home).map(|()| account)
        })
    }

    pub fn is_gmail(&self) -> bool {
        matches!(self.access, Access::Gmail(_))
    }

    /// Whether this is a Gmail mailbox connected before labels were received.
    pub fn lacks_labels(&self) -> bool {
        matches!(&self.access, Access::Gmail(folders) if !folders.knows_labels())
    }

    /// Whether this folder of Gmail repeats the others under a name not known
    /// yet: they change with the language of the account.
    pub fn repeats(&self, name: &str) -> bool {
        matches!(&self.access, Access::Gmail(folders) if !folders.leaves_out(name))
    }

    /// Asks Gmail for its folders again, and keeps them.
    pub fn learn_folders(&self, home: &Home) -> Result<Self, Error> {
        let access = Access::Gmail(google::sign_in(home, &self.address)?);
        let account = Self { access, ..self.clone() };
        account.save(home)?;
        account.write_configs(home)?;
        Ok(account)
    }

    pub fn is_outlook(&self) -> bool {
        self.access == Access::Outlook
    }

    /// Whether its server can be asked for the mails of a period. AgentMail
    /// refuses the search it takes: all of them are received.
    pub fn is_dated(&self) -> bool {
        !matches!(self.access, Access::Servers { .. })
    }

    /// None for those of the trials, on another server.
    pub fn service(&self) -> Option<Service> {
        match self.access {
            Access::Gmail(_) => Some(Service::Google),
            Access::Outlook => Some(Service::Microsoft),
            Access::Servers { .. } => None,
        }
    }

    /// Whether the server files what is sent by itself.
    pub fn files_sent(&self) -> bool {
        matches!(self.access, Access::Gmail(_) | Access::Outlook | Access::Servers { files_sent: true, .. })
    }

    /// What a failed exchange means to the person.
    pub fn failure(&self, home: &Home, reason: &str) -> Error {
        match self.access {
            Access::Gmail(_) if google::is_refused(reason) => Error::SignIn,
            Access::Gmail(_) => Error::Offline,
            Access::Outlook if reason.contains("Resolve the credentials") => ortie::refusal(home),
            // It says so too when it is asked too much: it passes.
            Access::Outlook if reason.contains("not connected") => Error::Offline,
            Access::Outlook | Access::Servers { .. } => failure(reason),
        }
    }

    /// Whether an exchange failed because this mailbox may not send.
    pub fn is_send_blocked(&self, reason: &str) -> bool {
        self.is_outlook() && microsoft::is_send_blocked(reason)
    }

    fn save(&self, home: &Home) -> Result<(), Error> {
        let saved = serde_json::to_vec_pretty(self).map_err(|error| Error::Storage(error.to_string()))?;
        // Whole or not at all: a cut leaves the previous file.
        let partial = home.data.join("compte.partiel");
        fs::write(&partial, saved)?;
        Ok(fs::rename(&partial, home.data.join(FILE))?)
    }

    fn try_servers(&mut self, home: &Home) -> Result<(), Error> {
        let config = home.data.join("serveur.toml");
        let mut refusal = Error::SignIn;
        for tried in [Mechanism::Plain, Mechanism::Login] {
            if let Access::Servers { mechanism, .. } = &mut self.access {
                *mechanism = tried;
            }
            fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", self.servers(home)))?;
            let answer = tools::call(&home.tools.himalaya, &config, &["mailbox", "list"])?;
            if answer.code == 0 {
                return Ok(());
            }
            home.log("connexion", &answer.reason());
            refusal = failure(&answer.reason());
        }
        Err(refusal)
    }

    fn servers(&self, home: &Home) -> String {
        let Access::Servers { imap, smtp, mechanism, .. } = &self.access else { return String::new() };
        let mechanism = match mechanism {
            Mechanism::Plain => "plain",
            Mechanism::Login => "login",
        };
        let (address, password) = (quoted(&self.address), command_line(&home.tools.vault("lire", &home.secret())));
        format!(
            "imap.server = {}\nimap.sasl.{mechanism}.username = {address}\n\
             imap.sasl.{mechanism}.password.command = {password}\n\
             smtp.server = {}\nsmtp.sasl.plain.username = {address}\nsmtp.sasl.plain.password.command = {password}\n",
            quoted(imap),
            quoted(smtp),
        )
    }

    /// Writes what Neverest and Himalaya read. The second needs no server and
    /// no secret: agents can use it while the window is closed.
    pub fn write_configs(&self, home: &Home) -> Result<(), Error> {
        let store = quoted(home.store().to_string_lossy());
        let access = match &self.access {
            Access::Gmail(folders) => google::neverest_config(home, &self.address, folders)?,
            Access::Outlook => microsoft::neverest_config(home, &self.address)?,
            // Archiving is a move, which a server takes as an addition and a
            // deletion. The window asks for no other deletion.
            Access::Servers { .. } => format!(
                "imap.collection.create = false\nimap.collection.rename = false\nimap.collection.delete = false\n\
                 imap.item.create = true\nimap.item.delete = true\n{}",
                self.servers(home)
            ),
        };
        // The agents ask for the recent mails alone; the window says each time
        // how far back it looks.
        let since = match self.is_dated() {
            true => format!("mail.filter.since = \"{}d\"\n", Period::of(&home.common()).recent()),
            false => String::new(),
        };
        let neverest = format!("[accounts.{NAME}]\nstore.root = {store}\n{since}{access}");
        fs::write(home.neverest_config(), neverest)?;
        fs::write(home.carillon_config(), carillon_config(&access))?;
        let himalaya = format!(
            "[accounts.{NAME}]\ndefault = true\nemail = {}\npimdir.root = {store}\npimdir.account = \"{NAME}\"\n",
            quoted(&self.address),
        );
        Ok(fs::write(home.himalaya_config(), himalaya)?)
    }

    /// Takes the key out of the vault, and the copy of the mails off this
    /// computer. The mails do not change on the server.
    pub fn forget(home: &Home) -> Result<(), Error> {
        vault::erase(&home.secret())?;
        Self::remove_files(home)
    }

    fn remove_files(home: &Home) -> Result<(), Error> {
        let files = [
            "neverest.toml",
            "himalaya.toml",
            "ortie.toml",
            "carillon.toml",
            crate::drafts::FILE,
            crate::moves::FILE,
            crate::previews::FILE,
            crate::kept::FILE,
            crate::kept::PARTIAL,
            crate::agents::RECEIVED,
            crate::agents::FAILED,
            crate::requests::FILE,
            crate::period::REACHED,
        ];
        let journals = ["reste", "echange", "envoi", "libelles", "connexion", "acces", "ecoute", "listes"];
        let journals = journals.map(|kind| format!("journal-{kind}.txt"));
        let remove = |name: &str| match fs::remove_file(home.data.join(name)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        files.into_iter().chain(journals.iter().map(String::as_str)).try_for_each(remove)?;
        crate::whole::forget(&home.data)?;
        // An agent that was reading may hold it for a moment.
        erase_folder(&home.store())?;
        // Last: the folder is not free for another account until it is empty.
        Ok(remove(FILE)?)
    }
}

/// Connects an account. Its secret is the one of before if that fails: an
/// account that worked goes on.
fn with_access(home: &Home, connect: impl FnOnce() -> Result<Account, Error>) -> Result<Account, Error> {
    fs::create_dir_all(&home.data)?;
    // Left by an account that could not be taken off whole: another one would
    // find its mails.
    if !home.data.join(FILE).exists() {
        Account::remove_files(home)?;
    }
    let before = vault::read(&home.secret())?;
    let outcome = connect();
    if outcome.is_err() {
        match before {
            Some(secret) => vault::keep(&home.secret(), &secret)?,
            None => vault::erase(&home.secret())?,
        }
    }
    outcome
}

/// What Carillon is told: the same server and the same access, to hear of the
/// inbox alone. A connection hears of one folder.
fn carillon_config(access: &str) -> String {
    let of_neverest = ["imap.collection.", "imap.item."];
    let is_access = |line: &&str| line.starts_with("imap.") && !of_neverest.iter().any(|key| line.starts_with(key));
    let lines: Vec<_> = access.lines().filter(is_access).collect();
    format!("[accounts.{NAME}]\nimap.mailbox = \"INBOX\"\n{}\n", lines.join("\n"))
}

/// What a failure of the servers means to the person.
fn failure(reason: &str) -> Error {
    let reason = reason.to_lowercase();
    let refused = ["authenticat", "login failed", "invalid credentials", "sasl"];
    if refused.iter().any(|word| reason.contains(word)) { Error::SignIn } else { Error::Offline }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Tools, tools::Answer};
    use std::path::PathBuf;

    fn home(name: &str) -> Home {
        let none = PathBuf::new;
        let tools = Tools {
            neverest: none(),
            himalaya: none(),
            ortie: none(),
            carillon: none(),
            microsoft: none(),
            vault: Vec::new(),
        };
        let data = std::env::temp_dir().join(format!("mail-{name}-{}", std::process::id()));
        fs::create_dir_all(data.join("mails/objets")).unwrap();
        Home { data, tools, number: 900_000 + std::process::id() }
    }

    fn outlook() -> Account {
        Account { address: "moi@boite.example".into(), access: Access::Outlook, blocked: false }
    }

    #[test]
    fn an_account_not_taken_off_whole_is_still_there() {
        let home = home("retrait");
        outlook().save(&home).unwrap();
        let of_it = ["mails/pimdir.db", crate::drafts::FILE, "journal-envoi.txt"].map(|name| home.data.join(name));
        of_it.iter().for_each(|file| fs::write(file, "x").unwrap());
        // Something keeps one of its files.
        let held = home.data.join("journal-acces.txt");
        fs::create_dir(&held).unwrap();
        assert!(Account::remove_files(&home).is_err());
        assert_eq!(Account::saved(&home), Some(outlook()), "la personne peut recommencer");

        fs::remove_dir(held).unwrap();
        Account::remove_files(&home).unwrap();
        assert_eq!(fs::read_dir(&home.data).unwrap().count(), 0);
        fs::remove_dir_all(home.data).unwrap();
    }

    #[test]
    fn a_new_account_finds_nothing_of_the_one_before() {
        let home = home("reste");
        let left = [home.data.join("mails/pimdir.db"), home.data.join(crate::drafts::FILE)];
        let leave = || left.iter().for_each(|file| fs::write(file, "x").unwrap());
        let there = || left.iter().filter(|file| file.exists()).count();
        leave();
        let mut found = None;
        let refused = with_access(&home, || {
            found = Some(there());
            Err(Error::SignIn)
        });
        assert_eq!((refused, found), (Err(Error::SignIn), Some(0)));

        // The same account again keeps its mails.
        fs::create_dir_all(home.store()).unwrap();
        leave();
        outlook().save(&home).unwrap();
        with_access(&home, || Ok(outlook())).unwrap();
        assert_eq!(there(), 2);
        fs::remove_dir_all(home.data).unwrap();
    }

    #[test]
    fn only_a_refused_sending_says_that_an_address_may_not_send() {
        let words = "SmtpClientAuthentication is disabled";
        let blocked = |report: serde_json::Value| {
            let json = serde_json::json!({"accounts": [{"report": report}]});
            outlook().is_send_blocked(&Answer { code: 4, json }.sending_errors())
        };
        assert!(blocked(serde_json::json!({"errors": [{"kind": "submitted", "error": words}]})));
        // Mails received or not, whose senders choose the words.
        assert!(!blocked(serde_json::json!({
            "itemPatch": [{"id": words}],
            "errors": [{"kind": "submitted", "id": words, "error": "timeout"}, {"kind": "unreached", "error": words}],
        })));
    }

    #[test]
    fn a_wrong_key_is_not_a_cut_network() {
        assert_eq!(failure("IMAP AUTHENTICATE PLAIN failed: NO"), Error::SignIn);
        assert_eq!(failure("IMAP LOGIN failed: NO"), Error::SignIn);
        assert_eq!(failure("Connection refused (os error 111)"), Error::Offline);
    }
}
