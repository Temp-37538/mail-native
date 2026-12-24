//! The account of the window: who it is, its servers, and the configuration
//! of the programs, written again at each start.
use crate::{
    Home,
    tools::{self, command_line, quoted},
    vault,
};
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::fs;

/// The name of the account in every configuration and in the store.
pub const NAME: &str = "compte";
/// The name of its secret in the vault.
const SECRET: &str = "compte-1";
const FILE: &str = "compte.json";

/// How a server takes the password. Not all of them say which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mechanism {
    Plain,
    Login,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub address: String,
    imap: String,
    smtp: String,
    mechanism: Mechanism,
    /// Whether the server files what is sent by itself.
    pub files_sent: bool,
}

pub fn is_address(text: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && !part.chars().any(|c| c.is_whitespace() || "@,;<>\"".contains(c));
    text.split_once('@').is_some_and(|(user, host)| plain(user) && plain(host) && host.contains('.'))
}

impl Account {
    /// The account of this address, with the servers its domain is known for.
    fn known(address: &str) -> Result<Self, Error> {
        let (imap, smtp, files_sent) = match (std::env::var("MAIL_SERVEURS"), address.rsplit('@').next()) {
            // For tests: a server of this computer, as « imap://… smtp://… ».
            (Ok(servers), _) => {
                let (imap, smtp) = servers.split_once(' ').unwrap_or_default();
                (imap.to_owned(), smtp.to_owned(), false)
            }
            (_, Some("agentmail.to")) => {
                ("imaps://imap.agentmail.to:993".into(), "smtps://smtp.agentmail.to:465".into(), true)
            }
            (_, Some("gmail.com" | "googlemail.com")) => {
                return Err(Error::Refused(
                    "Gmail arrive bientôt. Pour l'instant, utilise l'adresse AgentMail.".into(),
                ));
            }
            _ => return Err(Error::Refused("Pour l'instant, seules les adresses AgentMail sont acceptées.".into())),
        };
        Ok(Self { address: address.to_owned(), imap, smtp, mechanism: Mechanism::Plain, files_sent })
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
        fs::create_dir_all(&home.data)?;
        vault::keep(SECRET, key)?;
        let outcome = account.try_servers(home).and_then(|()| {
            let saved = serde_json::to_vec_pretty(&account).map_err(|error| Error::Storage(error.to_string()))?;
            Ok(fs::write(home.data.join(FILE), saved)?)
        });
        let _ = fs::remove_file(home.data.join("serveur.toml"));
        if outcome.is_err() {
            vault::erase(SECRET)?;
        }
        outcome.map(|()| account)
    }

    fn try_servers(&mut self, home: &Home) -> Result<(), Error> {
        let config = home.data.join("serveur.toml");
        let mut refusal = Error::SignIn;
        for mechanism in [Mechanism::Plain, Mechanism::Login] {
            self.mechanism = mechanism;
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
        let mechanism = match self.mechanism {
            Mechanism::Plain => "plain",
            Mechanism::Login => "login",
        };
        let mut vault = home.tools.vault.clone();
        vault.push(SECRET.into());
        let (address, password) = (quoted(&self.address), command_line(&vault));
        format!(
            "imap.server = {}\nimap.sasl.{mechanism}.username = {address}\n\
             imap.sasl.{mechanism}.password.command = {password}\n\
             smtp.server = {}\nsmtp.sasl.plain.username = {address}\nsmtp.sasl.plain.password.command = {password}\n",
            quoted(&self.imap),
            quoted(&self.smtp),
        )
    }

    /// Writes what Neverest and Himalaya read. The second needs no server and
    /// no secret: agents can use it while the window is closed.
    pub fn write_configs(&self, home: &Home) -> Result<(), Error> {
        let store = quoted(home.store().to_string_lossy());
        // Archiving is a move, which a server takes as an addition and a
        // deletion. The window asks for no other deletion.
        let neverest = format!(
            "[accounts.{NAME}]\nstore.root = {store}\n\
             imap.collection.create = false\nimap.collection.rename = false\nimap.collection.delete = false\n\
             imap.item.create = true\nimap.item.delete = true\n{}",
            self.servers(home)
        );
        fs::write(home.neverest_config(), neverest)?;
        let himalaya = format!(
            "[accounts.{NAME}]\ndefault = true\nemail = {}\npimdir.root = {store}\npimdir.account = \"{NAME}\"\n",
            quoted(&self.address),
        );
        Ok(fs::write(home.himalaya_config(), himalaya)?)
    }

    /// Takes the key out of the vault, and the copy of the mails off this
    /// computer. Nothing changes on the server.
    pub fn forget(home: &Home) -> Result<(), Error> {
        vault::erase(SECRET)?;
        for name in [FILE, "neverest.toml", "himalaya.toml", crate::drafts::FILE, crate::previews::FILE] {
            match fs::remove_file(home.data.join(name)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        if home.store().exists() {
            fs::remove_dir_all(home.store())?;
        }
        Ok(())
    }
}

/// What a failure of the servers means to the person.
pub fn failure(reason: &str) -> Error {
    let reason = reason.to_lowercase();
    let refused = ["authenticat", "login failed", "invalid credentials", "sasl"];
    if refused.iter().any(|word| reason.contains(word)) { Error::SignIn } else { Error::Offline }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_plain_address_is_taken() {
        assert!(is_address("essai.mail+1@example.org"));
        for text in ["", "essai", "essai@", "@example.org", "a@b.org, c@d.org", "a b@example.org", "a@localhost"] {
            assert!(!is_address(text), "{text}");
        }
    }

    #[test]
    fn a_wrong_key_is_not_a_cut_network() {
        assert_eq!(failure("IMAP AUTHENTICATE PLAIN failed: NO"), Error::SignIn);
        assert_eq!(failure("IMAP LOGIN failed: NO"), Error::SignIn);
        assert_eq!(failure("Connection refused (os error 111)"), Error::Offline);
    }
}
