//! `coffre` : ce qu'Ortie appelle pour lire et enregistrer ses jetons.
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("coffre : {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn run(arguments: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    use coffre::{Lock, SystemStore};
    use std::io::{IsTerminal, Read, Write, stdin, stdout};

    let store = SystemStore::new("mail-native");
    match arguments {
        ["lire", name] => {
            if stdout().is_terminal() {
                return Err("un secret ne s'affiche pas à l'écran".into());
            }
            let secret = {
                let _lock = Lock::take()?;
                coffre::read(&store, name)?.ok_or("rien d'enregistré sous ce nom")?
            };
            stdout().write_all(&secret)?;
            stdout().flush()?;
        }
        ["ecrire", name] => {
            let mut secret = Vec::new();
            stdin().read_to_end(&mut secret)?;
            if secret.is_empty() {
                return Err("rien à enregistrer".into());
            }
            let _lock = Lock::take()?;
            coffre::write(&store, name, &secret)?;
        }
        ["effacer", name] => {
            let _lock = Lock::take()?;
            coffre::erase(&store, name)?;
        }
        _ => return Err("usage : coffre lire|ecrire|effacer <nom>".into()),
    }
    Ok(())
}

#[cfg(not(windows))]
fn run(_: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    Err("le coffre n'existe que sous Windows".into())
}
