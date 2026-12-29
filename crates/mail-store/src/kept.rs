//! The mails of the lists as they were last read, kept in one file: at the
//! next start only what changed since is read from the store, which takes far
//! longer to tell thousands of mails. Without it, or if it is damaged, the
//! store is read whole.
use crate::{
    previews::Previews,
    store::{Mail, Mails, Queue, SEEN, STARRED, Shown, id},
};
use io_pimdir::{
    client::reader::PimdirChangeCursor,
    object::PimdirHash,
    placement::{PimdirFlags, PimdirLinkId},
};
use mail_data::{MailId, Person, Role, Summary};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    fs, io,
    path::Path,
    sync::Arc,
};

pub const FILE: &str = "listes.json";
/// The same, not complete yet.
pub const PARTIAL: &str = "listes.json.partiel";
/// To raise when `Mail::new` makes something else of the same mail, or when a
/// line here changes: the files of before are then left aside.
const FORMAT: u32 = 2;

/// Those told by their place here, the others by their name.
const USUAL: [Role; 6] = [Role::Inbox, Role::Drafts, Role::Sent, Role::Archive, Role::Spam, Role::Trash];

type Text<'a> = Cow<'a, str>;

#[derive(Serialize, Deserialize)]
struct Lists<'a> {
    format: u32,
    changed: i64,
    purges: i64,
    #[serde(borrow)]
    store: Text<'a>,
    incarnation: i64,
    collections: Cow<'a, [Shown]>,
    queue: Cow<'a, Queue>,
    /// The flags that some mail has, each set once.
    flags: Vec<Option<BTreeSet<String>>>,
    #[serde(borrow)]
    folders: Vec<List<'a>>,
}

#[derive(Serialize, Deserialize)]
struct List<'a> {
    usual: Option<usize>,
    #[serde(borrow)]
    name: Text<'a>,
    #[serde(borrow)]
    collection: Text<'a>,
    #[serde(borrow)]
    mails: Vec<Line<'a>>,
}

/// Its names would be most of the file.
#[derive(Serialize, Deserialize)]
struct Line<'a>(
    i64,
    #[serde(borrow)] Text<'a>,
    /* flags */ usize,
    #[serde(borrow)] Option<Text<'a>>,
    /* from */ #[serde(borrow)] Text<'a>,
    #[serde(borrow)] Text<'a>,
    /* to */ #[serde(borrow)] Text<'a>,
    /* subject */ #[serde(borrow)] Text<'a>,
    /* date */ i64,
    /* attached */ bool,
    /* written to */ Vec<(String, String)>,
    /* searched */ #[serde(borrow)] Text<'a>,
    /* its key */ u64,
    /* those it answers */ Cow<'a, [u64]>,
);

/// What the file tells: the state of the store it is from, and its folders.
pub struct Kept {
    pub changes: PimdirChangeCursor,
    pub collections: Vec<Shown>,
    pub queue: Queue,
    pub folders: Vec<Mails>,
}

/// The text of the file. None of the mails is on its way to another
/// folder of Gmail.
pub fn text(
    changes: &PimdirChangeCursor,
    collections: &[Shown],
    queue: &Queue,
    folders: &[Mails],
) -> serde_json::Result<Vec<u8>> {
    let mut flags = Vec::new();
    let mut places: HashMap<Option<&BTreeSet<String>>, usize> = HashMap::new();
    let mut lists = Vec::new();
    for folder in folders {
        let mut mails = Vec::with_capacity(folder.mails.len());
        for mail in &folder.mails {
            let known = mail.flags.known();
            let place = *places.entry(known).or_insert_with(|| {
                flags.push(known.cloned());
                flags.len() - 1
            });
            let summary = &mail.summary;
            mails.push(Line(
                mail.seq,
                mail.link.as_str().into(),
                place,
                mail.object.as_ref().map(|object| object.as_str().into()),
                Cow::from(&summary.from.name),
                Cow::from(&summary.from.address),
                Cow::from(&summary.to),
                Cow::from(&summary.subject),
                summary.date,
                summary.attached,
                mail.to.iter().map(|one| (one.name.clone(), one.address.clone())).collect(),
                Cow::from(&mail.searched),
                mail.key,
                Cow::from(&*mail.answers),
            ));
        }
        let name = if let Role::Own(name) = folder.role { name } else { "" };
        let usual = USUAL.iter().position(|role| *role == folder.role);
        lists.push(List { usual, name: name.into(), collection: Cow::from(&folder.collection), mails });
    }
    serde_json::to_vec(&Lists {
        format: FORMAT,
        changed: changes.changed,
        purges: changes.purges,
        store: Cow::from(&changes.store_id),
        incarnation: changes.incarnation,
        collections: collections.into(),
        queue: Cow::Borrowed(queue),
        flags,
        folders: lists,
    })
}

/// Written beside, then put in place: a stop leaves the one of before.
pub fn keep(data: &Path, text: &[u8]) -> io::Result<()> {
    let partial = data.join(PARTIAL);
    let written = fs::write(&partial, text).and_then(|()| fs::rename(&partial, data.join(FILE)));
    if written.is_err() {
        let _ = fs::remove_file(&partial);
    }
    written
}

pub fn open(data: &Path, account: u32, previews: &Previews) -> Option<Kept> {
    let text = fs::read(data.join(FILE)).ok()?;
    let lists: Lists = serde_json::from_slice(&text).ok().filter(|lists: &Lists| lists.format == FORMAT)?;
    let flags = lists.flags.into_iter().map(|flags| flags.map_or(PimdirFlags::Unknown, PimdirFlags::Known));
    let flags: Vec<_> = flags.map(Arc::new).collect();
    let previews = previews.known();
    let mail = |line: Line, folder: Role, collection: &str| {
        let Line(
            seq,
            link,
            place,
            object,
            from,
            address,
            to,
            subject,
            date,
            attached,
            written_to,
            searched,
            key,
            answers,
        ) = line;
        let flags = flags.get(place)?.clone();
        let preview = object.as_ref().and_then(|object| previews.get(&**object)).map(|words| words.to_string());
        let person = |(name, address)| Person { name, address };
        let summary = Summary {
            id: MailId { account, local: id(seq, collection) },
            folder,
            from: person((from.into_owned(), address.into_owned())),
            to: to.into_owned(),
            subject: subject.into_owned(),
            preview: preview.unwrap_or_default(),
            date,
            seen: flags.contains(SEEN),
            starred: flags.contains(STARRED),
            attached,
            thread: key,
        };
        Some(Mail {
            seq,
            link: PimdirLinkId(link.into_owned()),
            still: None,
            summary: Arc::new(summary),
            flags,
            object: object.map(|object| PimdirHash(object.into_owned())),
            to: written_to.into_iter().map(person).collect(),
            searched: searched.into_owned(),
            key,
            answers: answers.into(),
        })
    };
    let folder = |list: List| {
        let role = match list.usual {
            Some(usual) => *USUAL.get(usual)?,
            None => Role::own(&list.name),
        };
        let mails = list.mails.into_iter().map(|line| mail(line, role, &list.collection)).collect::<Option<_>>()?;
        Some(Mails { role, collection: list.collection.into_owned(), mails })
    };
    Some(Kept {
        folders: lists.folders.into_iter().map(folder).collect::<Option<_>>()?,
        collections: lists.collections.into_owned(),
        queue: lists.queue.into_owned(),
        changes: PimdirChangeCursor {
            changed: lists.changed,
            purges: lists.purges,
            store_id: lists.store.into_owned(),
            incarnation: lists.incarnation,
        },
    })
}
