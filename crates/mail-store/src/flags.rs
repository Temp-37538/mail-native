//! The flags changed here (read, starred), told to Gmail by themselves.
//!
//! In a whole exchange, Neverest first lists all the mails since the oldest one
//! changed: many seconds for one old mail. The engine of the store, which is
//! also the one of Neverest, needs none of it to tell a flag. It works out what
//! to say, and keeps what Gmail took as agreed between both: a later change made
//! elsewhere is then received, not undone. Himalaya speaks to Gmail.
use crate::{Home, account::NAME, google, store::told};
use io_pimdir::{
    change::{PimdirChange, PimdirChangeKind},
    client::{PimdirError, PimdirSourceStore, PimdirStore, run::PimdirRunError},
    collection::{PimdirCheckpoint, PimdirCollectionId, PimdirScope},
    load::PimdirLoadSelection,
    placement::PimdirHandle,
    remote::{
        PimdirEnumerate, PimdirEnumerated, PimdirFetchedItem, PimdirPushOutcome, PimdirPushResult, PimdirRemote,
        PimdirRemoteSnapshot, PimdirTier,
    },
    sync::{PimdirPushRights, PimdirSyncOptions},
};
use mail_data::Error;
use std::collections::BTreeMap;

/// What only Neverest can do, by a whole exchange.
fn no(why: &str) -> Error {
    Error::Refused(why.into())
}

/// Gmail, asked for nothing but flags. Anything else stops it, and is left to
/// Neverest.
struct Gmail<'a> {
    home: &'a Home,
    address: &'a str,
}

impl PimdirRemote for Gmail<'_> {
    type Error = Error;

    /// Says that nothing new was looked for: Neverest will, from the same point.
    fn enumerate(&mut self, folder: &PimdirCollectionId, asked: PimdirEnumerate) -> Result<PimdirEnumerated, Error> {
        let checkpoint = asked.checkpoint().ok_or_else(|| no("the folder has to be listed"))?;
        let now = google::numbering(self.home, self.address, folder.as_str())?;
        if now.is_none() || now != numbering(checkpoint) {
            return Err(no("the folder has other numbers"));
        }
        Ok(PimdirRemoteSnapshot::delta(Vec::new(), Vec::new(), checkpoint.clone()).into())
    }

    fn fetch(
        &mut self,
        _: &PimdirCollectionId,
        _: Vec<PimdirHandle>,
        _: PimdirTier,
    ) -> Result<Vec<PimdirFetchedItem>, Error> {
        Err(no("a mail has to be received"))
    }

    fn push(
        &mut self,
        folder: &PimdirCollectionId,
        changes: Vec<PimdirChange>,
    ) -> Result<Vec<PimdirPushResult>, Error> {
        let mut groups: BTreeMap<(&str, bool), Vec<&str>> = BTreeMap::new();
        for change in &changes {
            let PimdirChangeKind::SetFlags { handle, add, remove } = &change.kind else {
                return Err(no("there is more than flags"));
            };
            for (flags, on) in [(add, true), (remove, false)] {
                for flag in flags {
                    groups.entry((flag, on)).or_default().push(handle.as_str());
                }
            }
        }
        for ((flag, on), uids) in groups {
            if !google::flag(self.home, self.address, folder.as_str(), flag, on, &uids)? {
                return Err(no("a flag was not taken"));
            }
        }
        let taken = |change: &PimdirChange| PimdirPushResult {
            handle: change.handle().clone(),
            outcome: PimdirPushOutcome::Accepted,
            assigned: None,
            revision: None,
            relocated: false,
        };
        Ok(changes.iter().map(taken).collect())
    }
}

/// The numbering of a folder at its last reception: how Neverest 1.0.0 starts
/// what it writes there, before the last change it saw. Written otherwise, it
/// matches nothing and Neverest does it all.
fn numbering(checkpoint: &PimdirCheckpoint) -> Option<u64> {
    match checkpoint.0[..] {
        [a, b, c, d, _, _, _, _, _, _, _, _] => Some(u32::from_le_bytes([a, b, c, d]).into()),
        _ => None,
    }
}

/// What each of these folders was last received since. Nothing when one of
/// them was never received to the end, or is being received.
fn received(store: &PimdirSourceStore, folders: &[String]) -> Result<Option<Vec<PimdirScope>>, PimdirError> {
    let mut scopes = Vec::new();
    for folder in folders {
        let loaded = store.load(&folder.as_str().into(), &PimdirLoadSelection::Handles(Vec::new()))?;
        match (loaded.coverage, loaded.checkpoint, loaded.round) {
            (Some(coverage), Some(_), None) => scopes.push(coverage.scope),
            _ => return Ok(None),
        }
    }
    Ok(Some(scopes))
}

/// Has the store take the flags that wait in its queue, and Gmail those of these
/// folders. Whether Gmail has them all: if not, a whole exchange has to follow.
/// What Gmail lacks stays marked in the store until then, as when Neverest is
/// cut.
pub fn tell(home: &Home, address: &str, folders: &[String]) -> Result<bool, Error> {
    // Another program may be receiving.
    let store = match PimdirStore::open_current(home.store()) {
        Ok(store) => store,
        Err(PimdirError::Owned(_)) => return Ok(false),
        Err(error) => return Err(told(error)),
    };
    let mut store = store.for_account(NAME).for_source(format!("{NAME}/imap")).map_err(told)?;
    let Some(scopes) = received(&store, folders).map_err(told)? else { return Ok(false) };
    let drained = store.drain().map_err(told)?;
    if drained.parked + drained.skipped + drained.retried > 0 {
        return Ok(false);
    }
    let rights = PimdirPushRights { flags: true, content: false, add: false, remove: false };
    for (folder, scope) in folders.iter().zip(scopes) {
        let options = PimdirSyncOptions { rights, scope, ..Default::default() };
        match store.sync(folder.as_str(), options, &mut Gmail { home, address }) {
            Ok(report) if report.rejected + report.unanswered + report.refused == 0 => {}
            Ok(_) => return Ok(false),
            Err(PimdirRunError::Remote(error)) => return Err(error),
            Err(PimdirRunError::Store(error)) => return Err(told(error)),
            Err(PimdirRunError::Coroutine(error)) => return Err(no(&error.to_string())),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_numbering_written_as_expected_is_read() {
        let read = |bytes: &[u8]| numbering(&PimdirCheckpoint(bytes.to_vec()));
        assert_eq!(read(&[1, 2, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9]), Some(513));
        assert_eq!(read(&[1, 2, 0, 0]), None);
        assert_eq!(read(b"{\"validity\":513}"), None);
    }
}
