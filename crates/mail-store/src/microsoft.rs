//! Connecting an Outlook mailbox, over IMAP and SMTP.
//!
//! Not over Microsoft Graph: since November 2026 it answers « accepted » to
//! mails of personal accounts that then never arrive (`550 5.7.501 AS(130)`).
//! SMTP says at once whether it takes a mail.
use crate::{Home, account::NAME, ortie, tools, tools::quoted};
use mail_data::Error;
use std::{env, fs, path::PathBuf, sync::atomic::AtomicBool};

/// How far back mails are brought to this computer.
const SINCE: &str = "90d";
const SERVERS: &str = "imap.server = \"imaps://outlook.office365.com:993\"\n\
                       smtp.server = \"smtp://smtp-mail.outlook.com:587\"\nsmtp.starttls = true\n";

/// For tests: the folder of a Microsoft of this computer
/// (`outils/faux-microsoft`).
fn fake() -> Option<PathBuf> {
    env::var_os("MAIL_MICROSOFT").map(PathBuf::from)
}

fn write_ortie(home: &Home, address: &str) -> Result<(), Error> {
    let application = fake().map_or_else(|| home.tools.microsoft.clone(), |folder| folder.join("microsoft.toml"));
    let asked = format!(
        "scopes = [\"offline_access\", \"https://outlook.office.com/IMAP.AccessAsUser.All\", \
         \"https://outlook.office.com/SMTP.Send\"]\nextras.login_hint = {}\n",
        quoted(address)
    );
    ortie::write_config(home, &application, &asked)
}

fn servers(home: &Home, address: &str) -> Result<String, Error> {
    let servers = fake().map(|folder| fs::read_to_string(folder.join("reseau.toml"))).transpose()?;
    let (address, token) = (quoted(address), ortie::token_command(home));
    Ok(format!(
        "{}imap.sasl.xoauth2.username = {address}\nimap.sasl.xoauth2.token.command = {token}\n\
         smtp.sasl.xoauth2.username = {address}\nsmtp.sasl.xoauth2.token.command = {token}\n",
        servers.as_deref().unwrap_or(SERVERS),
    ))
}

/// What Neverest is told of the account, after the place of its store.
pub fn neverest_config(home: &Home, address: &str) -> Result<String, Error> {
    write_ortie(home, address)?;
    // Archiving is a move, for which Neverest asks both permissions. The
    // window never asks for a deletion.
    Ok(format!(
        "mail.filter.since = \"{SINCE}\"\n\
         imap.collection.create = false\nimap.collection.rename = false\nimap.collection.delete = false\n\
         imap.item.create = true\nimap.item.delete = true\n{}",
        servers(home, address)?
    ))
}

/// Whether Microsoft keeps this mailbox from sending through other programs
/// than its own, as it does for many recent accounts. Nothing left then.
pub fn is_send_blocked(reason: &str) -> bool {
    reason.contains("SmtpClientAuthentication is disabled") || reason.contains("5.7.139")
}

/// Has the person accept in the browser that `open` shows, then tries the
/// mailbox. Answers whether it may send.
pub fn sign_in(home: &Home, address: &str, open: impl FnOnce(&str), given_up: &AtomicBool) -> Result<bool, Error> {
    write_ortie(home, address)?;
    ortie::sign_in(home, "Microsoft", open, given_up)?;
    let config = home.data.join("serveur.toml");
    fs::write(&config, format!("[accounts.{NAME}]\ndefault = true\n{}", servers(home, address)?))?;
    let answer = tools::call(&home.tools.himalaya, &config, &["account", "check"]);
    let _ = fs::remove_file(config);
    let answer = answer?;
    let failure = |name: &str| {
        let backends = answer.json["accounts"][0]["backends"].as_array().into_iter().flatten();
        let mut found = backends.filter(|backend| backend["backend"] == name);
        found.next().map(|backend| if backend["ok"] == true { None } else { Some(backend.to_string()) })
    };
    let (Some(reading), Some(sending)) = (failure("imap"), failure("smtp")) else {
        home.log("acces", &answer.reason());
        return Err(ortie::refusal(home));
    };
    for reason in [&reading, &sending].into_iter().flatten() {
        home.log("acces", reason);
    }
    if let Some(reason) = reading {
        return Err(unread(&reason));
    }
    Ok(!sending.is_some_and(|reason| is_send_blocked(&reason)))
}

/// Why the mailbox did not open once Microsoft gave the access.
fn unread(reason: &str) -> Error {
    let reason = reason.to_lowercase();
    if ["not connected", "authenticat"].iter().any(|word| reason.contains(word)) {
        return Error::Refused(
            "Microsoft a donné l'accès, mais n'ouvre pas cette boîte. Vérifie que l'adresse est bien celle du compte \
             que tu as choisi. Sinon, sur outlook.com, ouvre Paramètres, Courrier, « Transfert et IMAP », active \
             IMAP, puis réessaie."
                .into(),
        );
    }
    Error::Offline
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailbox_kept_from_sending_is_not_a_wrong_sign_in() {
        let blocked = "535 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Mailbox.";
        assert!(is_send_blocked(blocked));
        assert!(!is_send_blocked("535 5.7.3 Authentication unsuccessful"));
    }

    #[test]
    fn a_closed_mailbox_is_not_a_cut_network() {
        assert!(matches!(unread("NO User is authenticated but not connected."), Error::Refused(_)));
        assert_eq!(unread("Connection refused (os error 111)"), Error::Offline);
    }
}
