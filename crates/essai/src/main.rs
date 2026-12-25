//! `essai` : prouve la base de l'étape 1, sans interface.
//!
//! Le même parcours sert à la répétition, sur un faux serveur mail de cette
//! machine, et à l'essai réel, sur une boîte Gmail d'essai.
mod account;
mod imap;
mod rehearsal;
mod run;
mod tools;

use account::{Account, Gmail};
use std::{
    io::{Write, stdin, stdout},
    process::ExitCode,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (outcome, wait) = match arguments[..] {
        [] => (gmail(), true),
        ["effacer"] => (Gmail::erase(), true),
        ["repetition", jar] => (rehearsal::start(jar).and_then(|account| run::all(&account)), false),
        ["imap", imap, smtp] => (imap::open(imap, smtp).and_then(|account| run::all(&account)), false),
        _ => {
            (Err("usage : essai [effacer | repetition <greenmail.jar> | imap <serveur> <serveur smtp>]".into()), false)
        }
    };
    let code = match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("\nARRÊT : {error}");
            ExitCode::FAILURE
        }
    };
    if wait {
        // Opened by a double click, the window closes with the program.
        let _ = ask("\nEntrée pour fermer.");
    }
    code
}

fn gmail() -> Result<()> {
    println!("Essai de la base mail sur une boîte Gmail D'ESSAI, pas ta boîte principale.\n");
    println!("- Les mails des 30 derniers jours sont copiés sur ce PC.");
    println!("- Un brouillon est créé, et un mail est envoyé de la boîte à elle-même.");
    println!("- Rien n'est supprimé dans la boîte.");
    println!("- « essai.exe effacer » retire ensuite la copie et l'accès de ce PC.\n");
    let address = ask("Adresse Gmail d'essai : ")?;
    if !account::is_address(&address) {
        return Err("ce n'est pas une adresse mail".into());
    }
    let account = Gmail::open(address)?;
    run::all(&account)
}

pub fn ask(question: &str) -> Result<String> {
    print!("{question}");
    stdout().flush()?;
    let mut answer = String::new();
    if stdin().read_line(&mut answer)? == 0 {
        return Err("aucune réponse".into());
    }
    Ok(answer.trim().into())
}

pub fn agree(account: &impl Account, question: &str) -> Result<bool> {
    Ok(account.is_automatic() || ask(question)?.eq_ignore_ascii_case("oui"))
}
