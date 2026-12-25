//! A real mailbox opened with a password, for runs nobody attends.
use crate::{
    Result,
    account::{Account, NAME, is_address},
    tools::{self, command_line, quoted},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The name of the password in the vault.
const SECRET: &str = "imap-essai";
const SENT: &str = "Sent";
/// A port nothing listens on.
const NOWHERE: &str = "127.0.0.1:9";

pub struct Imap {
    address: String,
    folder: PathBuf,
    /// The configuration of Neverest, with the servers and without them.
    online: String,
    offline: String,
}

impl Drop for Imap {
    fn drop(&mut self) {
        if let Ok(coffre) = tools::path("coffre") {
            let _ = Command::new(coffre).args(["effacer", SECRET]).status();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Takes the address and the password from the environment, which no process
/// list shows, and keeps the password in the vault for the time of the run.
pub fn open(imap: &str, smtp: &str) -> Result<Imap> {
    let read = |name: &str| std::env::var(name).map_err(|_| format!("la variable {name} manque"));
    let address = read("ESSAI_ADRESSE")?.trim().to_owned();
    if !is_address(&address) {
        return Err("ESSAI_ADRESSE n'est pas une adresse mail".into());
    }
    let coffre = tools::path("coffre")?;
    let mut child = Command::new(&coffre).args(["ecrire", SECRET]).stdin(Stdio::piped()).spawn()?;
    child.stdin.take().ok_or("entrée du coffre fermée")?.write_all(read("ESSAI_MOT_DE_PASSE")?.trim().as_bytes())?;
    if !child.wait()?.success() {
        return Err("le coffre refuse le mot de passe".into());
    }
    let folder = std::env::temp_dir().join(format!("mail-native-imap-{}", std::process::id()));
    fs::create_dir_all(&folder)?;
    let mut account = Imap { address, folder, online: String::new(), offline: String::new() };
    account.write_configs(imap, smtp, &command_line(&coffre, &["lire", SECRET]))?;
    account.receive_one()?;
    Ok(account)
}

impl Imap {
    fn write_configs(&mut self, imap: &str, smtp: &str, password: &str) -> Result<()> {
        let address = quoted(&self.address);
        let store = quoted(self.folder.join("mails").to_string_lossy());
        let servers = |imap: &str, smtp: &str, mechanism: &str| {
            format!(
                "imap.server = {}\nimap.sasl.{mechanism}.username = {address}\n\
                 imap.sasl.{mechanism}.password.command = {password}\n\
                 smtp.server = {}\nsmtp.sasl.plain.username = {address}\nsmtp.sasl.plain.password.command = {password}\n",
                quoted(imap),
                quoted(smtp),
            )
        };
        // No date limit: AgentMail refuses the search it takes (SENTSINCE).
        let neverest = |servers: String| {
            format!(
                "[accounts.{NAME}]\nstore.root = {store}\n\
                 imap.collection.filter.include = [\"INBOX\", \"{SENT}\"]\n\
                 imap.collection.create = false\nimap.collection.rename = false\nimap.collection.delete = false\n\
                 imap.item.create = true\nimap.item.delete = false\n{servers}"
            )
        };
        fs::write(
            self.config("local"),
            format!(
                "[accounts.{NAME}]\ndefault = true\nemail = {address}\npimdir.root = {store}\n\
                 pimdir.account = \"{NAME}\"\nmailbox.alias.sent = \"{NAME}/imap/{SENT}\"\n"
            ),
        )?;
        // Servers take one or the other, and not all say which.
        let mut refusal = String::new();
        for mechanism in ["plain", "login"] {
            let online = servers(imap, smtp, mechanism);
            fs::write(self.config("serveur"), format!("[accounts.{NAME}]\ndefault = true\n{online}"))?;
            let answer = tools::call("himalaya", &self.config("serveur"), &["mailbox", "list"])?;
            if answer.code == 0 {
                let nowhere = |server: &str| {
                    let scheme = server.split_once("://").map_or("imaps", |(scheme, _)| scheme);
                    format!("{scheme}://{NOWHERE}")
                };
                self.online = neverest(online);
                self.offline = neverest(servers(&nowhere(imap), &nowhere(smtp), mechanism));
                return self.restore_network();
            }
            refusal = answer.reason();
        }
        Err(format!("le serveur refuse la connexion : {}", refusal.replace(&self.address, "<adresse>")).into())
    }

    /// Makes sure the mailbox holds a message to read.
    fn receive_one(&self) -> Result<()> {
        let server = |arguments: &[&str]| tools::call("himalaya", &self.config("serveur"), arguments);
        let message = ["message", "compose", "--from", &self.address, "--to", &self.address];
        let text = ["--subject", "Amorce de l'essai mail-native", "--body", "Un message ordinaire à retrouver."];
        let hide = |reason: String| reason.replace(&self.address, "<adresse>");
        let sent = server(&[&message[..], &text[..], &["--send", "--no-save"]].concat())?;
        if sent.code != 0 {
            return Err(format!("le serveur refuse l'envoi : {}", hide(sent.reason())).into());
        }
        let start = Instant::now();
        while server(&["envelope", "list", "-m", "INBOX"])?.json["envelopes"].as_array().is_none_or(Vec::is_empty) {
            if start.elapsed() > Duration::from_secs(120) {
                return Err("le premier mail envoyé n'arrive pas".into());
            }
            thread::sleep(Duration::from_secs(5));
        }
        Ok(())
    }
}

impl Account for Imap {
    fn is_automatic(&self) -> bool {
        true
    }
    fn address(&self) -> &str {
        &self.address
    }
    fn folder(&self) -> &Path {
        &self.folder
    }
    fn asks_for_copy(&self) -> bool {
        false
    }
    fn report(&self) -> PathBuf {
        PathBuf::from("rapport-imap.txt")
    }
    fn drafts(&self) -> Option<&str> {
        None
    }
    fn sent(&self) -> &str {
        SENT
    }
    /// The computer stays online: the servers alone are out of reach.
    fn cut_network(&self) -> Result<()> {
        Ok(fs::write(self.config("neverest"), &self.offline)?)
    }
    fn restore_network(&self) -> Result<()> {
        Ok(fs::write(self.config("neverest"), &self.online)?)
    }
}
