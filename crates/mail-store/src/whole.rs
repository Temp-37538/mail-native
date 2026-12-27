//! The small files of the app, each read and written whole.
use mail_data::Error;
use serde::de::DeserializeOwned;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

/// In the name of a file put aside.
const ASIDE: &str = "-abime-";

/// The entries of a file, none when it is not there. One that cannot be
/// understood is put aside, under the name answered: it must not keep the
/// mailbox from opening.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<(Vec<T>, Option<String>), Error> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Default::default()),
        // Held for a moment: taken as empty, the next save would erase it.
        Err(error) => return Err(error.into()),
    };
    if let Ok(entries) = serde_json::from_slice(&bytes) {
        return Ok((entries, None));
    }
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let names = (1..).map(|number| format!("{stem}{ASIDE}{number}.json"));
    let name = names.into_iter().find(|name| !file.with_file_name(name).exists()).expect("numbers have no end");
    fs::rename(file, file.with_file_name(&name))?;
    Ok((Vec::new(), Some(name)))
}

/// Whole or not at all: a cut leaves the previous file.
pub fn write(file: &Path, bytes: &[u8]) -> Result<(), Error> {
    let partial = file.with_extension("partiel");
    let mut written = fs::File::create(&partial)?;
    written.write_all(bytes)?;
    // On the disk before it takes the place of the other: else a power cut
    // could leave an empty file there.
    written.sync_all()?;
    drop(written);
    Ok(fs::rename(&partial, file)?)
}

/// Erases the files put aside in a folder.
pub fn forget(folder: &Path) -> std::io::Result<()> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_string_lossy().contains(ASIDE) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_understood_is_kept_aside() {
        let folder = std::env::temp_dir().join(format!("mail-entier-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("liste.json");
        assert_eq!(read::<u32>(&file), Ok((Vec::new(), None)));
        write(&file, b"[1, 2]").unwrap();
        assert_eq!(read(&file), Ok((vec![1, 2], None)));
        // Cut, then what a power cut leaves.
        for (bytes, name) in [(&b"[1, 2"[..], "liste-abime-1.json"), (&[0; 6], "liste-abime-2.json")] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(read::<u32>(&file), Ok((Vec::new(), Some(name.to_owned()))));
            assert_eq!((fs::read(folder.join(name)).unwrap().as_slice(), file.exists()), (bytes, false));
        }
        forget(&folder).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        // Held by another program, it is not lost.
        fs::create_dir(&file).unwrap();
        assert!(read::<u32>(&file).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
