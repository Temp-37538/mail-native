//! Connecting a mailbox by OAuth, which Ortie does: the person accepts in
//! their own browser, and only a token comes back, for the vault.
use crate::{
    Home,
    account::{NAME, SECRET},
    tools::{self, command_line},
};
use mail_data::Error;
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread::sleep,
    time::Duration,
};

const WAIT: Duration = Duration::from_millis(200);

/// Writes what Ortie reads: the application the service knows, from its file,
/// what is asked of it, and the vault.
pub fn write_config(home: &Home, application: &Path, asked: &str) -> Result<(), Error> {
    let application = fs::read_to_string(application)?;
    let known = application.lines().filter(|line| !line.starts_with('[') && !line.starts_with("default"));
    let config = format!(
        "[accounts.{NAME}]\ndefault = true\n{}\n{asked}storage.read.command = {}\nstorage.write.command = {}\n",
        known.collect::<Vec<_>>().join("\n"),
        command_line(&home.tools.vault("lire", SECRET)),
        command_line(&home.tools.vault("ecrire", SECRET)),
    );
    Ok(fs::write(home.ortie_config(), config)?)
}

/// The command that prints a token still good, for the other programs.
pub fn token_command(home: &Home) -> String {
    let (ortie, config) = (home.tools.ortie.to_string_lossy(), home.ortie_config());
    let words = [&*ortie, "token", "show", "-c", &*config.to_string_lossy()].map(str::to_owned);
    command_line(&words)
}

/// Has the person accept in the browser that `open` shows. `given_up` ends the
/// wait. `service` is its name in what the person reads.
pub fn sign_in(home: &Home, service: &str, open: impl FnOnce(&str), given_up: &AtomicBool) -> Result<(), Error> {
    // The person read what this gives access to above the button they pressed.
    let request = tools::call(&home.tools.ortie, &home.ortie_config(), &["auth", "get", "--agree-data-use"])?;
    let Some(page) = request.json["authorizationUri"].as_str().filter(|_| request.code == 0) else {
        home.log("acces", &request.reason());
        return Err(Error::Refused(format!("La connexion à {service} n'a pas pu commencer.")));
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
        home.log("acces", &answer.reason());
        return Err(Error::Refused(format!(
            "{service} n'a pas donné l'accès. Réessaie, et accepte sur la page de {service}."
        )));
    }
    Ok(())
}

/// Why no token could be had: the service took the access back, or cannot be
/// reached.
pub fn refusal(home: &Home) -> Error {
    match tools::call(&home.tools.ortie, &home.ortie_config(), &["token", "show"]) {
        Ok(answer) if answer.json["code"] == "grant-invalid" => Error::SignIn,
        _ => Error::Offline,
    }
}

/// Gives the access back to the service, if it has a way. Without internet it
/// stays in the list of the person's account, with no key left to use it.
pub fn revoke(home: &Home) {
    let config = fs::read_to_string(home.ortie_config()).unwrap_or_default();
    // Microsoft has none.
    if config.lines().any(|line| line.starts_with("endpoints.revocation"))
        && let Ok(answer) = tools::call(&home.tools.ortie, &home.ortie_config(), &["token", "revoke"])
        && answer.code != 0
    {
        home.log("acces", &answer.reason());
    }
}
