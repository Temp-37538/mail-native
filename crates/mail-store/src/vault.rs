//! Where the secrets of the accounts are: the vault of Windows, and nowhere
//! else. Elsewhere, for tests only, they stay in the memory of this program.
use mail_data::Error;

#[cfg(windows)]
mod system {
    use coffre::{Lock, Result, SystemStore};

    fn store() -> SystemStore {
        SystemStore::new("mail-native")
    }
    pub fn keep(name: &str, secret: &str) -> Result<()> {
        let _lock = Lock::take()?;
        coffre::write(&store(), name, secret.as_bytes())
    }
    pub fn erase(name: &str) -> Result<()> {
        let _lock = Lock::take()?;
        coffre::erase(&store(), name)
    }
    pub fn read(name: &str) -> Result<Option<Vec<u8>>> {
        let _lock = Lock::take()?;
        coffre::read(&store(), name)
    }
}

#[cfg(not(windows))]
mod system {
    use std::sync::Mutex;

    /// The variable the programs called find the secret in.
    pub const VARIABLE: &str = "MAIL_CLE";
    static SECRET: Mutex<Option<String>> = Mutex::new(None);

    pub fn keep(_: &str, secret: &str) -> coffre::Result<()> {
        *SECRET.lock().unwrap() = Some(secret.to_owned());
        Ok(())
    }
    pub fn erase(_: &str) -> coffre::Result<()> {
        *SECRET.lock().unwrap() = None;
        Ok(())
    }
    pub fn read(_: &str) -> coffre::Result<Option<Vec<u8>>> {
        Ok(SECRET.lock().unwrap().clone().map(String::into_bytes))
    }
}

#[cfg(not(windows))]
pub fn lend(command: &mut std::process::Command) {
    if let Ok(Some(secret)) = system::read("") {
        command.env(system::VARIABLE, String::from_utf8_lossy(&secret).into_owned());
    }
}

fn told(error: coffre::Error) -> Error {
    Error::Storage(error.to_string())
}

pub fn keep(name: &str, secret: &str) -> Result<(), Error> {
    system::keep(name, secret).map_err(told)
}

pub fn erase(name: &str) -> Result<(), Error> {
    system::erase(name).map_err(told)
}

/// The secret of this name, for the program that asks on its output.
pub fn read(name: &str) -> Result<Option<Vec<u8>>, Error> {
    system::read(name).map_err(told)
}
