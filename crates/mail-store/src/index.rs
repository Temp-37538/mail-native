//! The search index that Neverest keeps beside the mails, read for what a
//! search needs: which mails hold each word.
//!
//! `PimdirIndex` answers more than that: it opens each mail it finds again,
//! for a part of its text. With thousands of them, that was nearly all the
//! time of a search. Its tables are those of SEARCH.md, `search-v1`.
use io_pimdir::{client::reader::PimdirChangeCursor, search::fold};
use rusqlite::{Connection, OpenFlags, Result};
use std::{collections::HashSet, path::Path, time::Duration};

/// Where words are searched: not whom a mail goes to, as they all go to the
/// person.
const TEXTS: &str = r#"title body attachment "from""#;
const FILES: &str = "attachment";

/// The mails that hold each word, by their ids in the store.
#[derive(Debug, Default)]
pub struct Held {
    pub texts: Vec<HashSet<i64>>,
    pub files: Vec<HashSet<i64>>,
    /// The store it is the index of.
    store: Option<(String, i64)>,
}

/// What asks the index for the mails where a word begins with this: folded,
/// with its last part cut anywhere, as it is being typed. Nothing in it means
/// something else to the index.
fn asked(columns: &str, word: &str) -> String {
    let part = |word: &str| format!("\"{}\"*", fold::text(word).replace('"', "\"\""));
    let mut parts = vec![part(word)];
    // Folding a word here takes these apart, the index leaves them.
    let joined = word.replace("oe", "œ").replace("ae", "æ");
    if joined != word {
        parts.push(part(&joined));
    }
    format!("{{{columns}}} : ({})", parts.join(" OR "))
}

impl Held {
    /// Nothing before the first exchange ends: there is no index yet.
    pub fn look(store: &Path, texts: &[String], files: &[String]) -> Result<Self> {
        let path = store.join("index.db");
        if texts.is_empty() && files.is_empty() || !path.is_file() {
            return Ok(Self::default());
        }
        let index = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        index.busy_timeout(Duration::from_secs(2))?;
        // Every word in the same state of the index.
        let index = index.unchecked_transaction()?;
        let of = "SELECT store_id, store_incarnation FROM index_meta WHERE format_version = 'search-v1'";
        let of = index.query_row(of, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut search = index.prepare(
            "SELECT placement.seq FROM object_text JOIN placement ON placement.object = object_text.rowid \
             WHERE object_text MATCH ?1",
        )?;
        let mut all = |columns: &str, words: &[String]| -> Result<Vec<HashSet<i64>>> {
            words.iter().map(|word| search.query_map([asked(columns, word)], |row| row.get(0))?.collect()).collect()
        };
        Ok(Self { texts: all(TEXTS, texts)?, files: all(FILES, files)?, store: Some(of) })
    }

    pub fn is_of(&self, store: &PimdirChangeCursor) -> bool {
        self.store.as_ref().is_some_and(|(id, incarnation)| (id, *incarnation) == (&store.store_id, store.incarnation))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Home, KIND, Store, Tools, account::Account, account::NAME};
    use io_pimdir::{
        change::PimdirWriteOp,
        client::{
            PimdirSourceStore, PimdirStore,
            search::{PimdirIndex, PimdirIndexRefreshOptions},
        },
        hash::hash,
        object::PimdirObject,
        placement::{PimdirFlags, PimdirHandle, PimdirLevel, PimdirPlacement, PimdirStatus},
        summary::mail::derive,
    };
    use mail_data::{Found, Mailbox, Place, Query, Search};
    use std::{fs, path::PathBuf, sync::Arc};

    /// Puts mails in the inbox: the fields of each, and its text.
    fn put(store: &mut PimdirSourceStore, mails: &[(String, String)]) {
        let mut writes = Vec::new();
        for (at, (fields, text)) in mails.iter().enumerate() {
            let body = format!(
                "Message-ID: <{at}@essai.example>\r\nDate: 1 Jan 2026 10:00:00 +0000\r\n{fields}\r\n\
                 Content-Type: text/plain; charset=utf-8\r\n\r\n{text}"
            );
            let (body, flags) = (body.into_bytes(), PimdirFlags::from_iter(["\\Seen"]));
            let (derived, object) = (derive(&body), PimdirObject { hash: hash(&body), size: body.len() });
            writes.push(PimdirWriteOp::StoreObject { object: object.clone(), body: Some(body) });
            writes.push(PimdirWriteOp::UpsertPlacement(PimdirPlacement {
                sort_key: derived.sort_key,
                collection: "INBOX".into(),
                handle: PimdirHandle(at.to_string()),
                link_id: Some(derived.link_id),
                object: Some(object.hash),
                level: PimdirLevel::Full,
                summary: derived.summary,
                flags,
                status: PimdirStatus::Clean,
                conflict_revision: None,
                conflict_object: None,
                base: None,
                origin: None,
                server_object_id: None,
            }));
        }
        store.write(writes).unwrap();
    }

    #[test]
    fn a_search_finds_the_words_the_people_and_their_addresses() {
        let none = PathBuf::new;
        let tools = Tools {
            neverest: none(),
            himalaya: none(),
            ortie: none(),
            carillon: none(),
            microsoft: none(),
            vault: Vec::new(),
        };
        let data = std::env::temp_dir().join(format!("mail-index-{}", std::process::id()));
        let home = Home { data, tools, number: 1 };
        fs::create_dir_all(&home.data).unwrap();
        let mut store = PimdirStore::open(home.store()).unwrap().for_account(NAME).for_source("a").unwrap();
        store.ensure_collection("INBOX", KIND).unwrap();
        store.set_collection_name("INBOX", "INBOX").unwrap();
        let mail = |from: &str, cc: &str, subject: &str, text: &str| {
            let fields = format!("From: {from}\r\nTo: moi@agentmail.to\r\nCc: {cc}\r\nSubject: {subject}");
            (fields, text.to_owned())
        };
        let mut mails = vec![
            mail("Lea <lea.marval@atelier.example>", "zoe@nord.example", "Plan", "Au cœur du projet, le rendez-vous."),
            mail("Paul <paul@sud.example>", "", "Suite", "Demande à lea.marval@atelier.example de répondre à Škoda."),
        ];
        // More than were found before, each by its text alone.
        const MANY: usize = 2_100;
        mails.extend((0..MANY).map(|at| mail("x@y.example", "", "Lettre", &format!("abonnement {at}"))));
        put(&mut store, &mails);

        let mailbox = Store::open(home.clone(), Account::known("moi@agentmail.to").unwrap()).unwrap();
        let find = |typed: &str| {
            let search = Some(Search::new(typed));
            let query =
                Query { place: Place::Everywhere, search, unread_only: false, keep: None, blocked: Arc::default() };
            let mut found: Vec<_> = mailbox.find(&query).unwrap();
            found.sort_by_key(|(place, _)| *place);
            found
                .into_iter()
                .map(|(place, mail)| (place, mail.subject.clone(), mail.id.local.clone()))
                .collect::<Vec<_>>()
        };
        let told =
            |typed: &str| find(typed).into_iter().map(|(place, subject, _)| (place, subject)).collect::<Vec<_>>();
        // Without an index, who and what about.
        assert_eq!((told("marval").len(), told("projet").len()), (1, 0));
        let mut index = PimdirIndex::open(home.store()).unwrap();
        index.refresh(&PimdirIndexRefreshOptions::default()).unwrap();

        let plan = |found| vec![(found, "Plan".to_owned())];
        let both = vec![(Found::People, "Plan".to_owned()), (Found::Text, "Suite".to_owned())];
        for typed in ["marval", "lea.marval@atelier.example", "lea.marval@ate"] {
            assert_eq!((typed, told(typed)), (typed, both.clone()));
        }
        // Written with one letter or two, joined, cut short, with one of those
        // it also goes to.
        for typed in ["coeur", "cœur", "\"rendez-vous\"", "rendez-vo", "\"coeur du pro\"", "zoe projet", "projet plan"]
        {
            assert_eq!((typed, told(typed)), (typed, plan(Found::Text)));
        }
        assert_eq!(told("škoda"), [(Found::Text, "Suite".to_owned())]);
        assert_eq!((told("abonnement").len(), told("abonnement 2099").len()), (MANY, 1));
        // Nothing in it means something to the index.
        for typed in ["body:", "projet*x", "(projet", "not", "{title} : x", "^", "--"] {
            assert!(!told(typed).contains(&(Found::People, "Plan".to_owned())), "{typed}");
        }
        assert!(!home.data.join("journal-recherche.txt").exists());

        let id = find("coeur").remove(0).2;
        let part = mailbox.passage(&id, &Search::new("rendez-vo").anywhere).unwrap();
        assert_eq!(part.as_deref(), Some("Au cœur du projet, le rendez-vous."));

        // Another copy of the store: its index is not the one of these mails.
        store.raise_incarnation(None).unwrap();
        assert!(told("abonnement").is_empty());
        drop((mailbox, index, store));
        let _ = fs::remove_dir_all(&home.data);
    }
}
