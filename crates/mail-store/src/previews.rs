//! The first words of each mail, read once from its body and kept.
use io_pimdir::{client::blobs::PimdirBlobs, object::PimdirHash};
use mail_data::text::preview;
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

pub const FILE: &str = "apercus.txt";

/// One line a mail: the name of its body, a tab, its words.
pub struct Previews {
    file: PathBuf,
    known: Mutex<HashMap<String, Arc<str>>>,
}

impl Previews {
    pub fn open(file: PathBuf) -> Self {
        let text = fs::read_to_string(&file).unwrap_or_default();
        // A line cut short by a stop has no end, and is read again.
        let whole = text.split_inclusive('\n').filter_map(|line| line.strip_suffix('\n')?.split_once('\t'));
        let known = whole.map(|(hash, words)| (hash.to_owned(), words.into())).collect();
        Self { file, known: Mutex::new(known) }
    }

    pub fn known(&self) -> MutexGuard<'_, HashMap<String, Arc<str>>> {
        self.known.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Reads the bodies not read yet. Whether there were any.
    pub fn complete(&self, blobs: &PimdirBlobs, hashes: Vec<PimdirHash>) -> io::Result<bool> {
        let missing: Vec<_> = {
            let known = self.known();
            hashes.into_iter().filter(|hash| !known.contains_key(hash.as_str())).collect()
        };
        for some in missing.chunks(200) {
            let mut lines = String::new();
            let mut read = Vec::new();
            for hash in some {
                let Some(body) = blobs.get(hash)? else { continue };
                let words = preview(&crate::body_text(&body));
                lines += &format!("{}\t{words}\n", hash.as_str());
                read.push((hash.as_str().to_owned(), words.into()));
            }
            fs::OpenOptions::new().create(true).append(true).open(&self.file)?.write_all(lines.as_bytes())?;
            self.known().extend(read);
        }
        Ok(!missing.is_empty())
    }
}
