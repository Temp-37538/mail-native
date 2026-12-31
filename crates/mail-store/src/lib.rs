//! Une vraie boîte mail. Neverest tient à jour une copie locale (pimdir) ; la
//! fenêtre la lit avec `io-pimdir` et y met ses actions en file, comme le font
//! Himalaya et les agents. Rien ici ne parle à un serveur directement.
mod account;
pub mod agents;
pub mod asks;
pub mod commands;
mod dark;
mod drafts;
mod ear;
mod enclose;
mod flags;
mod google;
mod homes;
mod images;
mod index;
mod kept;
mod laid;
pub mod mark;
mod microsoft;
mod moves;
mod ortie;
mod page;
mod parts;
mod pending;
pub mod period;
mod previews;
mod requests;
pub mod rights;
mod signatures;
mod store;
mod told;
mod tools;
pub mod vault;
mod whole;

pub use account::Account;
pub use dark::dark;
pub use enclose::{enclosed, enclosed_text};
pub use homes::{Homes, erase_folder};
pub use images::Images;
pub use page::{site, web_address};
pub use period::Period;
pub use rights::{Right, Rights, Sending};
pub use signatures::{Signature, Signatures};
pub use store::Store;
pub use tools::Tools;

use io_pimdir::search::extract::PimdirExtract;
use std::path::PathBuf;

/// What a mailbox of the store holds.
const KIND: &str = "message/rfc822";

/// Where everything of an account is on this computer.
#[derive(Debug, Clone)]
pub struct Home {
    pub data: PathBuf,
    pub tools: Tools,
    /// The one that tells this account from the others.
    pub number: u32,
}

impl Home {
    /// The name of its secret in the vault.
    pub fn secret(&self) -> String {
        format!("compte-{}", self.number)
    }

    /// The folder of the app, common to all the accounts.
    fn common(&self) -> PathBuf {
        let up = if self.number == 1 { 0 } else { 2 };
        self.data.ancestors().nth(up).unwrap_or(&self.data).to_owned()
    }

    fn store(&self) -> PathBuf {
        self.data.join("mails")
    }

    fn neverest_config(&self) -> PathBuf {
        self.data.join("neverest.toml")
    }

    fn ortie_config(&self) -> PathBuf {
        self.data.join("ortie.toml")
    }

    fn himalaya_config(&self) -> PathBuf {
        self.data.join("himalaya.toml")
    }

    fn carillon_config(&self) -> PathBuf {
        self.data.join("carillon.toml")
    }

    /// Keeps the last failure of each kind, to be read by whoever repairs.
    fn log(&self, kind: &str, reason: &str) {
        let _ = std::fs::write(self.data.join(format!("journal-{kind}.txt")), reason);
    }
}

/// The text of a mail, from its HTML when it has no other.
fn body_text(message: &[u8]) -> String {
    if !parts::is_readable(message) {
        return parts::REFUSED.into();
    }
    let text = PimdirExtract::text(KIND, message).unwrap_or_default().body;
    text.replace("\r\n", "\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_found_in_a_mail_laid_out_by_its_sender() {
        let html = "<style>.a{color:#123456}</style><table><tr><td><h1>Vérifie ton identité</h1></td></tr>\
            <tr><td><p>Saisis ce code pour te connecter à ton compte&nbsp;:</p></td></tr>\
            <tr><td><strong style=\"letter-spacing:4px\">482913</strong></td></tr>\
            <tr><td><p>Il expire dans 10 minutes.</p><p>Atelier, 75011 Paris</p></td></tr></table>";
        let mail = format!("Subject: Connexion\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}");
        let text = body_text(mail.as_bytes());
        assert_eq!(mail_data::code::code("Connexion", &text).as_deref(), Some("482913"), "{text}");
    }
}
