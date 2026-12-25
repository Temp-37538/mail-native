//! Secrets of any size in the vault of the system.
//!
//! One entry of the Windows Credential Manager holds 2560 bytes, less than
//! some OAuth tokens. A secret is cut into parts, and a head entry says which
//! parts are current. The head is written last: a write cut short leaves the
//! previous secret readable.
use std::fmt;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Lock, SystemStore};

/// The most bytes one entry holds (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
pub const ENTRY_LIMIT: usize = 2560;

#[derive(Debug, PartialEq)]
pub enum Error {
    /// A name that would mix with the entries of another secret.
    Name,
    /// The entries do not add up to a secret.
    Damaged,
    /// The system refused, with its error code.
    System(&'static str, u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => write!(f, "nom refusé : lettres minuscules, chiffres et tirets seulement"),
            Self::Damaged => write!(f, "secret incomplet dans le coffre : il faut se reconnecter"),
            Self::System(action, code) => write!(f, "le coffre de Windows refuse ({action}, erreur {code})"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Named entries of at most `ENTRY_LIMIT` bytes. `set` replaces.
pub trait Store {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>>;
    fn set(&self, name: &str, value: &[u8]) -> Result<()>;
    /// Removing an entry that is not there is no error.
    fn remove(&self, name: &str) -> Result<()>;
    /// The names starting with `prefix`.
    fn list(&self, prefix: &str) -> Result<Vec<String>>;
}

/// The current parts of a secret: their generation, count and total size.
struct Head {
    generation: u64,
    parts: usize,
    size: usize,
}

impl Head {
    fn read(store: &impl Store, name: &str) -> Result<Option<Self>> {
        let Some(bytes) = store.get(name)? else { return Ok(None) };
        let text = String::from_utf8(bytes).map_err(|_| Error::Damaged)?;
        let mut fields = text.split(' ');
        let mut next = || fields.next().and_then(|field| field.parse::<u64>().ok()).ok_or(Error::Damaged);
        Ok(Some(Self { generation: next()?, parts: next()? as usize, size: next()? as usize }))
    }
}

fn check(name: &str) -> Result<()> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if name.is_empty() || name.len() > 64 || !name.chars().all(allowed) { Err(Error::Name) } else { Ok(()) }
}

pub fn read(store: &impl Store, name: &str) -> Result<Option<Vec<u8>>> {
    check(name)?;
    let Some(head) = Head::read(store, name)? else { return Ok(None) };
    let mut secret = Vec::new();
    for part in 0..head.parts {
        secret.extend(store.get(&format!("{name}/{}/{part}", head.generation))?.ok_or(Error::Damaged)?);
    }
    if secret.len() == head.size { Ok(Some(secret)) } else { Err(Error::Damaged) }
}

pub fn write(store: &impl Store, name: &str, secret: &[u8]) -> Result<()> {
    check(name)?;
    // A damaged head must not prevent a new sign-in from replacing it.
    let current = match Head::read(store, name) {
        Ok(head) => head.map_or(0, |head| head.generation),
        Err(Error::Damaged) => 0,
        Err(error) => return Err(error),
    };
    let generation = current.wrapping_add(1);
    let parts = secret.chunks(ENTRY_LIMIT);
    let head = format!("{generation} {} {}", parts.len(), secret.len());
    for (part, bytes) in parts.enumerate() {
        store.set(&format!("{name}/{generation}/{part}"), bytes)?;
    }
    store.set(name, head.as_bytes())?;
    let kept = format!("{name}/{generation}/");
    for entry in store.list(&format!("{name}/"))? {
        if !entry.starts_with(&kept) {
            store.remove(&entry)?;
        }
    }
    Ok(())
}

pub fn erase(store: &impl Store, name: &str) -> Result<()> {
    check(name)?;
    store.remove(name)?;
    for entry in store.list(&format!("{name}/"))? {
        store.remove(&entry)?;
    }
    Ok(())
}

/// Removes every secret, even those whose owner is no longer known.
pub fn erase_all(store: &impl Store) -> Result<()> {
    store.list("")?.iter().try_for_each(|entry| store.remove(entry))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
    };

    /// Refuses every write once `writes_left` reaches zero.
    struct Memory {
        entries: RefCell<BTreeMap<String, Vec<u8>>>,
        writes_left: Cell<usize>,
    }

    impl Memory {
        fn new() -> Self {
            Self { entries: RefCell::default(), writes_left: Cell::new(usize::MAX) }
        }
    }

    impl Store for Memory {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
            Ok(self.entries.borrow().get(name).cloned())
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<()> {
            assert!(value.len() <= ENTRY_LIMIT);
            let left = self.writes_left.get().checked_sub(1).ok_or(Error::System("test", 1))?;
            self.writes_left.set(left);
            self.entries.borrow_mut().insert(name.into(), value.into());
            Ok(())
        }
        fn remove(&self, name: &str) -> Result<()> {
            self.entries.borrow_mut().remove(name);
            Ok(())
        }
        fn list(&self, prefix: &str) -> Result<Vec<String>> {
            Ok(self.entries.borrow().keys().filter(|name| name.starts_with(prefix)).cloned().collect())
        }
    }

    fn secret(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn every_size_comes_back_whole() {
        let store = Memory::new();
        for size in [0, 1, ENTRY_LIMIT, ENTRY_LIMIT + 1, 3 * ENTRY_LIMIT, 9000, 10] {
            write(&store, "compte", &secret(size)).unwrap();
            assert_eq!(read(&store, "compte").unwrap(), Some(secret(size)));
        }
        // The head and the only part of the last secret.
        assert_eq!(store.entries.borrow().len(), 2);
    }

    #[test]
    fn a_write_cut_short_keeps_the_previous_secret() {
        let store = Memory::new();
        write(&store, "compte", &secret(6000)).unwrap();
        for writes in 0..3 {
            store.writes_left.set(writes);
            assert!(write(&store, "compte", b"nouveau, coupe en trois".repeat(300).as_slice()).is_err());
            assert_eq!(read(&store, "compte").unwrap(), Some(secret(6000)));
        }
    }

    #[test]
    fn erasing_leaves_nothing_and_spares_the_others() {
        let store = Memory::new();
        write(&store, "compte", &secret(6000)).unwrap();
        write(&store, "compte-2", b"autre").unwrap();
        erase(&store, "compte").unwrap();
        assert_eq!(read(&store, "compte").unwrap(), None);
        assert_eq!(read(&store, "compte-2").unwrap(), Some(b"autre".to_vec()));
        assert_eq!(store.entries.borrow().len(), 2);
    }

    #[test]
    fn all_can_be_erased_at_once() {
        let store = Memory::new();
        write(&store, "compte-1", &secret(6000)).unwrap();
        write(&store, "compte-2", b"autre").unwrap();
        erase_all(&store).unwrap();
        assert!(store.entries.borrow().is_empty());
    }

    #[test]
    fn a_missing_part_is_said_and_can_be_replaced() {
        let store = Memory::new();
        write(&store, "compte", &secret(6000)).unwrap();
        store.remove("compte/1/1").unwrap();
        assert_eq!(read(&store, "compte"), Err(Error::Damaged));
        write(&store, "compte", b"nouveau").unwrap();
        assert_eq!(read(&store, "compte").unwrap(), Some(b"nouveau".to_vec()));
    }

    #[test]
    fn a_name_cannot_reach_other_entries() {
        for name in ["", "a/1", "A", "a*", "é"] {
            assert_eq!(read(&Memory::new(), name), Err(Error::Name));
        }
    }
}
