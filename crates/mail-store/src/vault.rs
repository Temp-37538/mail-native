//! Where the secrets of the accounts are: the vault of Windows, and nowhere
//! else. Elsewhere, for tests only, in files of the temporary folder.
use mail_data::Error;

#[cfg(windows)]
mod system {
    use coffre::{Lock, Result, SystemStore};

    fn store() -> SystemStore {
        SystemStore::new("mail-native")
    }
    pub fn keep(name: &str, secret: &[u8]) -> Result<()> {
        let _lock = Lock::take()?;
        coffre::write(&store(), name, secret)
    }
    pub fn erase(name: &str) -> Result<()> {
        let _lock = Lock::take()?;
        coffre::erase(&store(), name)
    }
    pub fn erase_all() -> Result<()> {
        let _lock = Lock::take()?;
        coffre::erase_all(&store())
    }
    pub fn read(name: &str) -> Result<Option<Vec<u8>>> {
        let _lock = Lock::take()?;
        coffre::read(&store(), name)
    }
}

#[cfg(not(windows))]
mod system {
    use coffre::{Error, Result};
    use std::{fs, io, path::PathBuf};

    fn file(name: &str) -> Result<PathBuf> {
        let folder = super::folder();
        fs::create_dir_all(&folder).map_err(refused)?;
        Ok(folder.join(name))
    }
    fn refused(error: io::Error) -> Error {
        Error::System("fichier", error.raw_os_error().unwrap_or_default() as u32)
    }
    fn absent<T: Default>(outcome: io::Result<T>) -> Result<T> {
        match outcome {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
            outcome => outcome.map_err(refused),
        }
    }
    pub fn keep(name: &str, secret: &[u8]) -> Result<()> {
        fs::write(file(name)?, secret).map_err(refused)
    }
    pub fn erase(name: &str) -> Result<()> {
        absent(fs::remove_file(file(name)?))
    }
    pub fn erase_all() -> Result<()> {
        absent(fs::remove_dir_all(super::folder()))
    }
    pub fn read(name: &str) -> Result<Option<Vec<u8>>> {
        absent(fs::read(file(name)?).map(Some))
    }
}

/// Where the tests keep their secrets.
#[cfg(not(windows))]
fn folder() -> std::path::PathBuf {
    std::env::temp_dir().join("mail-native-coffre-essai")
}

/// The command of [`crate::Tools::vault`] for the tests.
#[cfg(not(windows))]
pub fn command() -> Vec<String> {
    let script = format!(
        "mkdir -p '{0}' && cd '{0}' || exit 1; case $0 in lire) cat \"$1\";; ecrire) cat > \"$1\";; esac",
        folder().display()
    );
    vec!["sh".into(), "-c".into(), script]
}

fn told(error: coffre::Error) -> Error {
    Error::Storage(error.to_string())
}

pub fn keep(name: &str, secret: &[u8]) -> Result<(), Error> {
    system::keep(name, secret).map_err(told)
}

pub fn erase(name: &str) -> Result<(), Error> {
    system::erase(name).map_err(told)
}

/// Erases the secrets of all the accounts, known or not.
pub fn erase_all() -> Result<(), Error> {
    system::erase_all().map_err(told)
}

/// The secret of this name, for the program that asks on its output.
pub fn read(name: &str) -> Result<Option<Vec<u8>>, Error> {
    system::read(name).map_err(told)
}
