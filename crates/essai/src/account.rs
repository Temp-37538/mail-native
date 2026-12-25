//! The mailbox the run goes over, and the configuration of each program.
use crate::{
    Result, ask,
    tools::{self, command_line, quoted},
};
use std::{
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// The name of the account in every configuration.
pub const NAME: &str = "essai";
/// The name of the Gmail token in the vault.
const SECRET: &str = "gmail-essai";

pub trait Account {
    /// Whether the run goes without asking anything.
    fn is_automatic(&self) -> bool;
    fn address(&self) -> &str;
    fn folder(&self) -> &Path;
    /// Whether to ask Neverest for the copy in the sent mailbox. A server may
    /// file it itself.
    fn asks_for_copy(&self) -> bool {
        true
    }
    /// Where the report goes.
    fn report(&self) -> PathBuf;
    /// The mailbox of the drafts, as the server names it. None where the
    /// server keeps no draft it is given.
    fn drafts(&self) -> Option<&str>;
    /// The mailbox of the sent messages, as the server names it.
    fn sent(&self) -> &str;
    fn cut_network(&self) -> Result<()>;
    fn restore_network(&self) -> Result<()>;

    fn config(&self, name: &str) -> PathBuf {
        self.folder().join(format!("{name}.toml"))
    }
}

pub fn is_address(text: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && !part.chars().any(|c| c.is_whitespace() || "@,;<>\"".contains(c));
    text.split_once('@').is_some_and(|(user, host)| plain(user) && plain(host) && host.contains('.'))
}

/// What Himalaya needs to work on the local store: no server, no secret.
pub fn write_local_config(folder: &Path, address: &str) -> Result<()> {
    let text = format!(
        "[accounts.{NAME}]\ndefault = true\nemail = {}\npimdir.root = {}\npimdir.account = {}\n",
        quoted(address),
        quoted(folder.join("mails").to_string_lossy()),
        quoted(NAME),
    );
    Ok(fs::write(folder.join("local.toml"), text)?)
}

pub struct Gmail {
    address: String,
    folder: PathBuf,
}

impl Gmail {
    fn data_folder() -> Result<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA").ok_or("cet essai se lance sous Windows")?;
        Ok(PathBuf::from(base).join("mail-native-essai"))
    }

    pub fn open(address: String) -> Result<Self> {
        let folder = Self::data_folder()?;
        let owner = folder.join("adresse.txt");
        match fs::read_to_string(&owner) {
            Ok(previous) if previous != address => {
                return Err("un essai existe déjà pour une autre adresse : lance d'abord « essai.exe effacer »".into());
            }
            Ok(_) => {}
            Err(_) => {
                fs::create_dir_all(&folder)?;
                fs::write(&owner, &address)?;
            }
        }
        let account = Self { address, folder };
        account.write_configs()?;
        account.sign_in()?;
        Ok(account)
    }

    fn write_configs(&self) -> Result<()> {
        let coffre = tools::path("coffre")?;
        // The Google application, fetched from Ortie's documentation when the
        // package is built. Another one can take its place in this file.
        let application = std::env::current_exe()?.with_file_name("google.toml");
        let application = fs::read_to_string(application).map_err(|_| "google.toml manque à côté d'essai")?;
        let ortie = format!(
            "{application}\nscopes = [\"https://mail.google.com/\"]\nextras.login_hint = {}\n\
             storage.read.command = {}\nstorage.write.command = {}\n",
            quoted(&self.address),
            command_line(&coffre, &["lire", SECRET]),
            command_line(&coffre, &["ecrire", SECRET]),
        );
        let ortie_config = self.config("ortie");
        fs::write(&ortie_config, ortie)?;

        let ortie_config = ortie_config.to_string_lossy();
        let token = command_line(&tools::path("ortie")?, &["token", "show", "-c", &ortie_config]);
        let neverest = format!(
            "[accounts.{NAME}]\nstore.root = {}\nmail.filter.since = \"30d\"\n\
             gmail.auth.token.command = {token}\n\
             gmail.collection.filter.include = [\"INBOX\", \"SENT\", \"DRAFT\"]\n\
             gmail.collection.create = false\ngmail.collection.rename = false\ngmail.collection.delete = false\n\
             gmail.item.create = true\ngmail.item.delete = false\n",
            quoted(self.folder.join("mails").to_string_lossy()),
        );
        fs::write(self.config("neverest"), neverest)?;
        fs::write(
            self.config("serveur"),
            format!("[accounts.{NAME}]\ndefault = true\ngmail.auth.token.command = {token}\n"),
        )?;
        write_local_config(&self.folder, &self.address)
    }

    fn sign_in(&self) -> Result<()> {
        let config = self.config("ortie");
        // Its output holds the token: read here, shown nowhere.
        if Command::new(tools::path("ortie")?).args(["token", "show", "-c"]).arg(&config).output()?.status.success() {
            return Ok(());
        }
        println!("\nConnexion à Google. L'application s'appelle Pimalaya. Google prévient qu'elle n'est pas");
        println!("vérifiée : « Paramètres avancés », puis « Accéder à… ».\n");
        let status = Command::new(tools::path("ortie")?).args(["auth", "get", "-c"]).arg(&config).status()?;
        if status.success() { Ok(()) } else { Err("connexion à Google refusée ou abandonnée".into()) }
    }

    /// Removes the token from the vault and the copy of the mail.
    pub fn erase() -> Result<()> {
        let status = Command::new(tools::path("coffre")?).args(["effacer", SECRET]).status()?;
        if !status.success() {
            return Err("l'accès n'a pas pu être retiré du coffre".into());
        }
        let folder = Self::data_folder()?;
        if folder.exists() {
            fs::remove_dir_all(&folder)?;
        }
        println!("La copie des mails et l'accès sont retirés de ce PC.");
        println!("Pour retirer aussi l'accès côté Google : https://myaccount.google.com/connections");
        Ok(())
    }
}

fn is_online() -> bool {
    let Ok(mut addresses) = "gmail.googleapis.com:443".to_socket_addrs() else { return false };
    addresses.any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(3)).is_ok())
}

impl Account for Gmail {
    fn is_automatic(&self) -> bool {
        false
    }
    fn address(&self) -> &str {
        &self.address
    }
    fn folder(&self) -> &Path {
        &self.folder
    }
    fn report(&self) -> PathBuf {
        self.folder.join("rapport.txt")
    }
    fn drafts(&self) -> Option<&str> {
        Some("DRAFT")
    }
    fn sent(&self) -> &str {
        "SENT"
    }
    fn cut_network(&self) -> Result<()> {
        ask("\nCoupe internet (mode avion, ou câble débranché), puis Entrée.")?;
        while is_online() {
            ask("Internet répond encore. Coupe-le, puis Entrée.")?;
        }
        Ok(())
    }
    fn restore_network(&self) -> Result<()> {
        ask("\nRemets internet, puis Entrée.")?;
        while !is_online() {
            ask("Gmail ne répond pas encore. Attends quelques secondes, puis Entrée.")?;
        }
        Ok(())
    }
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
}
