//! What step 1 has to prove, in order. It stops at the first failure.
use crate::{
    Result,
    account::{Account, NAME},
    agree,
    tools::{self, Answer},
};
use serde_json::Value;
use std::{
    fmt::Write,
    fs, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How often, and how many times, a sync looks for a message just sent.
const WAIT: Duration = Duration::from_secs(5);
const TRIES: usize = 24;

/// Neverest could not reach a server: a later run picks the work up.
const INCOMPLETE: i32 = 4;

pub fn all(account: &impl Account) -> Result<()> {
    let mut report = String::new();
    for name in ["neverest", "himalaya", "ortie"] {
        writeln!(report, "{}", tools::version(name)?)?;
    }
    writeln!(report, "{} {}\n", std::env::consts::OS, std::env::consts::ARCH)?;
    let outcome = steps(account, &mut report);
    if let Err(error) = &outcome {
        writeln!(report, "ARRÊT : {error}")?;
    }
    // The report is made to be sent, and the screen to be photographed: neither
    // names anybody.
    let hide = |text: &str| text.replace(account.address(), "<adresse>");
    fs::write(account.report(), hide(&report))?;
    outcome.map_err(|error| hide(&error.to_string()))?;
    println!("\nTout est bon. Rapport, sans adresse ni contenu de mail :\n{}", account.report().display());
    Ok(())
}

fn step(report: &mut String, name: &str, work: impl FnOnce() -> Result<String>) -> Result<()> {
    print!("- {name}... ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let start = Instant::now();
    let outcome = work();
    let seconds = start.elapsed().as_secs_f32();
    let line = match &outcome {
        Ok(detail) => format!("OK en {seconds:.1} s, {detail}"),
        Err(_) => format!("ÉCHEC après {seconds:.1} s"),
    };
    println!("{line}");
    writeln!(report, "{name} : {line}")?;
    outcome.map(drop)
}

fn steps(account: &impl Account, report: &mut String) -> Result<()> {
    let local = account.config("local");
    let himalaya = |arguments: &[&str]| tools::call("himalaya", &local, arguments);
    let neverest = |arguments: &[&str]| tools::call("neverest", &account.config("neverest"), arguments);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let draft = format!("Brouillon d'essai mail-native {stamp}");
    let sent = format!("Envoi d'essai mail-native {stamp}");

    if !agree(account, "\nEnvoyer pendant l'essai un mail de cette boîte à elle-même ? (oui/non) ")? {
        return Err("envoi refusé, rien n'a été fait".into());
    }

    step(report, "Première synchro", || {
        neverest(&["sync", "--init"])?.success()?;
        Ok(format!("{} mails dans la boîte de réception", inbox(&himalaya)?.len()))
    })?;
    let sent_box = local_mailbox(&himalaya, account.sent())?;

    account.cut_network()?;
    step(report, "Réseau coupé : la synchro le dit", || {
        let code = neverest(&["sync"])?.code;
        if code == INCOMPLETE { Ok(format!("code {code}")) } else { Err(format!("code {code} inattendu").into()) }
    })?;
    step(report, "Réseau coupé : lecture et recherche", || {
        let messages = inbox(&himalaya)?;
        if messages.is_empty() {
            return Err("aucun mail récent : envoie un mail à cette boîte et recommence".into());
        }
        for message in &messages {
            let id = text(message, "id");
            let body = himalaya(&["message", "read", id])?.success()?;
            let Some(word) = searchable_word(text(&body, "text")) else { continue };
            let found = himalaya(&["pimdir", "search", word, "--page-size", "500"])?.success()?;
            if list(&found, "hits").iter().any(|hit| text(hit, "id") == id) {
                return Ok("mail lu, puis retrouvé par un mot de son texte".into());
            }
            return Err("un mot du mail lu n'est pas retrouvé par la recherche".into());
        }
        Err("aucun mail récent n'a de texte à chercher : envoie un mail simple à cette boîte et recommence".into())
    })?;
    if let Some(drafts) = account.drafts() {
        step(report, "Réseau coupé : brouillon", || {
            let drafts = local_mailbox(&himalaya, drafts)?;
            compose(&himalaya, account, &draft, &["--save", &drafts])?;
            neverest(&["sync", "--queue-only"])?.success()?;
            expect_one(&himalaya, &drafts, &draft)?;
            Ok("enregistré et visible".into())
        })?;
    } else {
        writeln!(report, "Brouillon : pas essayé, ce serveur n'en garde pas")?;
    }
    step(report, "Réseau coupé : envoi mis en attente", || {
        let copy = if account.asks_for_copy() { vec!["--save", &*sent_box] } else { vec!["--no-save"] };
        compose(&himalaya, account, &sent, &[&["--send"], &copy[..]].concat())?;
        // A failed sync must not lose it.
        let code = neverest(&["sync"])?.code;
        let queue = himalaya(&["pimdir", "queue", "list"])?.success()?;
        let waiting = list(&queue, "actions").iter().filter(|row| text(row, "kind") == "submit").count();
        if code != INCOMPLETE || waiting != 1 || !list(&queue, "parked").is_empty() {
            return Err(format!("code {code}, {waiting} envoi en attente : {queue}").into());
        }
        Ok("toujours en attente après une synchro ratée".into())
    })?;

    account.restore_network()?;
    step(report, "Réseau revenu : l'envoi part", || {
        let mut submitted = submitted(&neverest(&["sync"])?)?;
        let mut tries = 0;
        while count(&inbox(&himalaya)?, &sent) == 0 {
            tries += 1;
            if tries > TRIES {
                return Err(format!("{submitted} envoi annoncé, mais le mail n'arrive pas").into());
            }
            thread::sleep(WAIT);
            submitted += self::submitted(&neverest(&["sync"])?)?;
        }
        submitted += self::submitted(&neverest(&["sync"])?)?;
        if submitted == 1 { Ok("envoyé une fois, et reçu".into()) } else { Err(format!("{submitted} envois").into()) }
    })?;
    step(report, "Sur le serveur : ni perte ni double", || {
        let server = |arguments: &[&str]| tools::call("himalaya", &account.config("serveur"), arguments);
        if let Some(drafts) = account.drafts() {
            expect_one(&server, drafts, &draft)?;
        }
        expect_one(&server, "INBOX", &sent)?;
        Ok("chaque mail y est une fois".into())
    })?;
    step(report, "Agents : lecture seule", || {
        let tools = tools::mcp_tools(&local)?;
        let writing = ["send", "save", "add", "delete", "move", "copy", "create", "rename", "set", "remove", "seen"];
        for tool in &tools {
            let name = text(tool, "name");
            let arguments = tool["inputSchema"]["properties"].as_object().into_iter().flatten().map(|(key, _)| &**key);
            if let Some(word) = name.split('_').chain(arguments).find(|word| writing.contains(word)) {
                return Err(format!("l'outil {name} permet « {word} »").into());
            }
        }
        Ok(format!("{} outils, aucun n'écrit ni n'envoie", tools.len()))
    })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn envelopes(himalaya: &impl Fn(&[&str]) -> Result<Answer>, mailbox: &str) -> Result<Vec<Value>> {
    let answer = himalaya(&["envelope", "list", "-m", mailbox])?.success()?;
    Ok(list(&answer, "envelopes").to_vec())
}

fn inbox(himalaya: &impl Fn(&[&str]) -> Result<Answer>) -> Result<Vec<Value>> {
    envelopes(himalaya, "inbox")
}

fn count(envelopes: &[Value], subject: &str) -> usize {
    envelopes.iter().filter(|envelope| text(envelope, "subject") == subject).count()
}

fn expect_one(himalaya: &impl Fn(&[&str]) -> Result<Answer>, mailbox: &str, subject: &str) -> Result<()> {
    match count(&envelopes(himalaya, mailbox)?, subject) {
        1 => Ok(()),
        found => Err(format!("{found} « {subject} » dans {mailbox}, un seul attendu").into()),
    }
}

/// The id, in the local store, of the mailbox the server names `name`.
fn local_mailbox(himalaya: &impl Fn(&[&str]) -> Result<Answer>, name: &str) -> Result<String> {
    let answer = himalaya(&["mailbox", "list"])?.success()?;
    let mut ids = list(&answer, "mailboxes").iter().map(|mailbox| text(mailbox, "id"));
    let found = ids.find(|id| id.rsplit('/').next() == Some(name));
    Ok(found.ok_or_else(|| format!("le dossier {name} n'est pas dans la copie locale"))?.into())
}

fn compose(
    himalaya: &impl Fn(&[&str]) -> Result<Answer>,
    account: &impl Account,
    subject: &str,
    then: &[&str],
) -> Result<()> {
    let message = ["message", "compose", "--to", account.address(), "--subject", subject];
    let body = ["--body", "Mail d'essai de mail-native, à supprimer."];
    let receipt = himalaya(&[&message[..], &body[..], then].concat())?.success()?;
    if receipt["queued"] == true { Ok(()) } else { Err(format!("pas mis en file : {receipt}").into()) }
}

/// The messages a sync sent.
fn submitted(sync: &Answer) -> Result<usize> {
    let Some([run]) = sync.json["accounts"].as_array().map(Vec::as_slice) else {
        return Err(sync.reason().into());
    };
    if text(run, "account") != NAME || sync.code != 0 {
        return Err(sync.reason().into());
    }
    Ok(list(&run["report"], "submitted").len())
}

/// A word plain enough to mean the same to the search and to the message.
fn searchable_word(body: &str) -> Option<&str> {
    body.split_whitespace().find(|word| (6..=20).contains(&word.len()) && word.chars().all(|c| c.is_ascii_lowercase()))
}
