//! The mailbox of an account, as the window asks for it.
use crate::{
    Home, KIND, Right, Rights, Sending,
    account::{Account, NAME},
    agents, asks, body_text,
    drafts::{self, Drafts, Entry, File, is_draft},
    ear::Ear,
    flags, google,
    index::Held,
    kept::{self, Kept},
    laid,
    moves::{self, Move, Moves},
    parts::{self, Parts},
    period::{Look, Period, Reached, floor},
    previews::{self, Previews},
    requests::{self, Requests},
    told,
    tools::{self, Answer},
};
use chrono::{DateTime, Utc};
use io_pimdir::{
    client::{
        PimdirError, PimdirStore,
        producer::{PimdirActionStatus, PimdirEnqueue, PimdirProducer},
        reader::{PimdirChangeCursor, PimdirCollection, PimdirItem, PimdirReader},
    },
    codec::{PimdirAction, PimdirActionHandle},
    intent::{PimdirSubmit, SUBMIT},
    object::PimdirHash,
    placement::{PimdirFlags, PimdirLinkId},
    summary::{PimdirAddress, PimdirSummary, mail},
};
use jiff::Timestamp;
use mail_data::{
    Attachment, Before, Blocked, Change, Draft, Error, Exchange, Folder, Found, Joined, MOST_JOINED, MailId, Mailbox,
    Message, Person, Query, Request, Role, Search, Service, Summary,
    rich::{self, Bold},
    search::{Looked, searched},
    text::{address_of, fold, is_address, is_of_outlook, passage, people, short_line},
    threads,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::sleep,
    time::{Duration, Instant},
};

/// How the queue tells the actions of the window from others.
const PRODUCER: &str = "mail-native";
pub(crate) const SEEN: &str = "\\Seen";
pub(crate) const STARRED: &str = "\\Flagged";
/// How many mails are read at once. The store matches the people of a page to
/// its mails one by one: a whole folder of 40,000 took it 8 seconds.
const PAGE: usize = 250;
/// More than a folder has.
const ALL: usize = i32::MAX as usize;
/// The store is read again whole when more changed than this, or than one mail
/// out of `PART`: a mail read alone takes longer than among others.
const FEW: usize = 500;
const PART: usize = 4;
/// The lists are kept again once more mails than this changed, and not more
/// often than this.
const UNKEPT: usize = 50;
const KEPT_FOR: Duration = Duration::from_secs(10 * 60);
/// What a list shows of a mail: its sender writes what they want.
const LONGEST_NAME: usize = 200;
const LONGEST_SUBJECT: usize = 1_000;
/// How many of those a mail goes to are searched here: the index has them all.
const MOST_SEARCHED: usize = 50;
/// A mail answers one other, a few at most: its sender writes what they want.
const MOST_ANSWERED: usize = 4;
/// Neverest did what it could: what is left waits for the next run.
const INCOMPLETE: i32 = 4;
/// How many mails one command moves: Windows cuts a longer one.
const ASKED_AT_ONCE: usize = 500;
/// The longest an agent keeps a mailbox from the window.
const AGENT: Duration = Duration::from_secs(10);

/// The longest Gmail is believed when it says that nothing changed.
const BELIEVED: Duration = Duration::from_secs(60 * 60);

/// A mail as the store has it.
#[derive(Clone)]
pub(crate) struct Mail {
    pub seq: i64,
    /// Its key in the store, by which its number on the server is found.
    pub link: PimdirLinkId,
    /// The folder where the store still has it, when it is on its way to the
    /// one that shows it.
    pub still: Option<String>,
    pub summary: Arc<Summary>,
    pub flags: Arc<PimdirFlags>,
    pub object: Option<PimdirHash>,
    /// Those it goes to, for a mail of the person: a name is only what someone
    /// calls themselves.
    pub to: Vec<Person>,
    /// See [`searched`].
    pub searched: String,
    /// Its number among the conversations, and those of the mails it says it
    /// answers.
    pub key: u64,
    pub answers: Box<[u64]>,
}

pub(crate) struct Mails {
    pub role: Role,
    pub collection: String,
    /// The latest first.
    pub mails: Vec<Mail>,
}

/// A mail in a folder: its number, and the collection.
type Placed = (i64, String);

/// What a folder is made from: the id of its collection, its name and what it
/// is for.
pub(crate) type Shown = (String, String, Option<String>);

/// The actions that wait, and the mails each one touches: nothing when that is
/// not known.
pub(crate) type Queue = HashMap<i64, Option<Vec<Placed>>>;

/// What the store held when it was last read.
#[derive(Clone, PartialEq)]
struct Stamp {
    changes: PimdirChangeCursor,
    /// Each exchange marks them all as changed, for its own needs: what they
    /// are is compared instead.
    collections: Vec<Shown>,
    queue: Queue,
    previews: usize,
    moves: u64,
    /// The moves asked of Gmail: a mail, and where it goes.
    moved: HashSet<Placed>,
}

/// The mails an action of the queue changes.
fn touched(action: &PimdirAction, collection: &str) -> Option<Vec<Placed>> {
    let here = |seq: &i64| (*seq, collection.to_owned());
    match action {
        PimdirAction::SetFlags { seq, .. } => Some(vec![here(seq)]),
        PimdirAction::Move { seq, to } => Some(vec![here(seq), (*seq, to.0.clone())]),
        PimdirAction::Unknown { kind, .. } if kind == SUBMIT => Some(Vec::new()),
        _ => None,
    }
}

struct State {
    reader: Option<PimdirReader>,
    stamp: Option<Stamp>,
    folders: Vec<Mails>,
    /// How many mails changed since the lists were kept, see [`crate::kept`].
    unkept: usize,
    drafts: Drafts,
    /// The moves given to Neverest since the start, by the id each gave.
    queued: HashMap<String, PimdirActionHandle>,
    /// Those that Gmail is asked, see [`crate::moves`].
    moves: Moves,
    /// The mails whose flags left the queue, and Gmail may not have: the next
    /// reception goes back to them.
    untold: HashSet<i64>,
}

/// What Gmail said of its folders just before an exchange that brought all.
struct Watch {
    marks: BTreeMap<String, String>,
    /// How the exchange was asked: another period or access brings other mails.
    account: Account,
    days: u32,
    at: Instant,
}

impl Watch {
    /// Whether there is nothing to bring since `before`.
    fn is_as(&self, before: &Self) -> bool {
        let same = (&self.marks, &self.account, self.days) == (&before.marks, &before.account, before.days);
        same && before.at.elapsed() < BELIEVED
    }
}

pub struct Store {
    home: Home,
    account: RwLock<Account>,
    /// The person is giving the access again: nothing is exchanged meanwhile.
    renewing: AtomicBool,
    /// An agent waits for the new mails, or the server has some.
    wanted: Arc<AtomicBool>,
    /// Whether to have the server tell of the new mails, see [`Store::listen`].
    listens: AtomicBool,
    ear: Mutex<Option<Ear>>,
    state: Mutex<State>,
    /// Apart, to be read while the state is busy.
    requests: Mutex<Requests>,
    previews: Previews,
    /// One exchange at a time. Holds what the last one could not believe,
    /// see [`Store::receive`].
    exchange: Mutex<Vec<Value>>,
    /// See [`Store::watch`]. Not kept: the first exchange of a start is whole.
    watched: Mutex<Option<Watch>>,
    /// When the lists were last kept, see [`crate::kept`].
    kept: Mutex<Option<Instant>>,
    /// What the agents ask for, as written in the configuration they use.
    recent: AtomicU32,
    /// Tells agents that this program has the mailbox, see [`crate::asks`].
    lock: Mutex<Option<fs::File>>,
    /// Taken off this computer: its folder may be the one of another account.
    removed: AtomicBool,
}

pub(crate) fn told(error: PimdirError) -> Error {
    Error::Storage(format!("Le stockage des mails refuse : {error}"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The usual folder a mailbox is, as its server says, else by its names.
pub(crate) fn role(collection: &PimdirCollection) -> Option<Role> {
    match collection.role.as_deref() {
        Some("inbox") => return Some(Role::Inbox),
        Some("sent") => return Some(Role::Sent),
        Some("drafts") => return Some(Role::Drafts),
        Some("trash") => return Some(Role::Trash),
        Some("junk") => return Some(Role::Spam),
        Some("archive") => return Some(Role::Archive),
        _ => {}
    }
    let name = fold(collection.name.rsplit(['/', '.']).next().unwrap_or_default());
    match name.as_str() {
        "inbox" => Some(Role::Inbox),
        "sent" | "sent items" | "sent messages" | "sent mail" | "envoyes" | "elements envoyes" => Some(Role::Sent),
        "drafts" | "draft" | "brouillons" => Some(Role::Drafts),
        "trash" | "deleted" | "deleted items" | "deleted messages" | "corbeille" | "elements supprimes" => {
            Some(Role::Trash)
        }
        "spam" | "junk" | "junk e-mail" | "junk email" | "indesirables" | "courrier indesirable" => Some(Role::Spam),
        "archive" | "archives" => Some(Role::Archive),
        _ => None,
    }
}

/// Whether a folder shows what the others already do, as in Gmail.
fn repeats(role: Option<&str>) -> bool {
    matches!(role, Some("all" | "flagged" | "important"))
}

/// Whether a folder is left out: it repeats the others, or is one that Outlook
/// keeps for its other programs and has nothing in it.
fn is_aside(name: &str, role: Option<&str>, is_empty: bool) -> bool {
    repeats(role) || is_empty && is_of_outlook(own_name(name))
}

/// The name of a folder of the person. Outlook can put them in the inbox.
fn own_name(name: &str) -> &str {
    match name.split_at_checked("inbox/".len()) {
        Some((inbox, rest)) if inbox.eq_ignore_ascii_case("inbox/") && !rest.is_empty() => rest,
        _ => name,
    }
}

/// The mailboxes of the store, in its order.
fn collections(reader: &PimdirReader) -> Result<Vec<PimdirCollection>, Error> {
    let mut collections = reader.list_collections_by_account(Some(NAME)).map_err(told)?;
    collections.retain(|collection| collection.kind.starts_with(KIND));
    Ok(collections)
}

/// The folders of the store, each with its mails.
fn read_all(reader: &PimdirReader, home: &Home, previews: &Previews) -> Result<Vec<Mails>, Error> {
    let mut folders: Vec<Mails> = Vec::new();
    let mut collections = collections(reader)?;
    // Those aside whatever they hold are not read.
    collections.retain(|collection| !repeats(collection.role.as_deref()));
    // What the server says goes before a name, and « Archive » before
    // « Famille/Archive », which is the person's.
    collections.sort_by_key(|one| (one.role.is_none(), one.name.matches('/').count()));
    for collection in collections {
        let usual = role(&collection).filter(|role| folders.iter().all(|folder| folder.role != *role));
        let role = usual.unwrap_or_else(|| Role::own(own_name(&collection.name)));
        let mail = |item| Mail::new(item, home.number, role, &collection.id, previews);
        let mails = mails_of(reader, &collection.id, mail)?;
        if is_aside(&collection.name, collection.role.as_deref(), mails.is_empty()) {
            continue;
        }
        folders.push(Mails { role, collection: collection.id, mails });
    }
    join(&mut folders);
    Ok(folders)
}

/// Tells each mail its conversation. The trash counts too: a mail deleted still
/// joins those around it.
fn join(folders: &mut [Mails]) {
    let mut joined = threads::Joined::default();
    let mails = || folders.iter().flat_map(|folder| &folder.mails);
    mails().for_each(|mail| joined.join(mail.key, &mail.answers));
    for mail in folders.iter_mut().flat_map(|folder| &mut folder.mails) {
        let thread = joined.thread(mail.key);
        if mail.summary.thread != thread {
            mail.summary = Arc::new(Summary { thread, ..(*mail.summary).clone() });
        }
    }
}

/// The mails of a folder, the latest first. Each page is made into mails at
/// once: what the store tells takes far more memory than what is kept.
fn mails_of(reader: &PimdirReader, collection: &str, mail: impl Fn(PimdirItem) -> Mail) -> Result<Vec<Mail>, Error> {
    let mut mails: Vec<Mail> = Vec::new();
    let mut last: Option<(String, i64)> = None;
    loop {
        let after = last.as_ref().map(|(key, seq)| (key.as_str(), *seq));
        let page = reader.list_summaries(collection, after, PAGE).map_err(told)?;
        let is_last = page.len() < PAGE;
        last = page.last().map(|item| (item.sort_key.clone(), item.seq));
        for mut mail in page.into_iter().map(&mail) {
            // Most have the same: a set of its own for each takes much more.
            if let Some(before) = mails.last().filter(|before| before.flags == mail.flags) {
                mail.flags = before.flags.clone();
            }
            mails.push(mail);
        }
        if is_last {
            return Ok(mails);
        }
    }
}

fn name(address: &PimdirAddress) -> &str {
    address.name.as_deref().filter(|name| !name.trim().is_empty()).unwrap_or(&address.address)
}

pub(crate) fn id(seq: i64, collection: &str) -> String {
    format!("{seq}@{collection}")
}

fn split(id: &str) -> Result<(i64, &str), Error> {
    let (seq, collection) = id.split_once('@').ok_or(Error::Missing)?;
    Ok((seq.parse().map_err(|_| Error::Missing)?, collection))
}

fn known(flags: &PimdirFlags) -> BTreeSet<String> {
    flags.known().cloned().unwrap_or_default()
}

impl Mail {
    fn new(item: PimdirItem, account: u32, folder: Role, collection: &str, previews: &Previews) -> Self {
        let PimdirItem { seq, link_id: link, flags, object, summary, .. } = item;
        let mail = match summary {
            Some(PimdirSummary::Mail(mail)) => Some(mail),
            _ => None,
        };
        let from = mail.as_ref().and_then(|mail| mail.from.first());
        let from = from.map_or_else(
            || Person { name: "Expéditeur inconnu".into(), address: String::new() },
            // Whoever wrote the mail chose it. Several addresses in one would
            // each get the answer: it has none then.
            |from| Person {
                name: short_line(name(from), LONGEST_NAME),
                address: Some(from.address.clone()).filter(|address| is_address(address)).unwrap_or_default(),
            },
        );
        let all = mail.as_ref().map(|mail| &*mail.to).unwrap_or_default();
        let to = all.iter().map(|one| short_line(name(one), LONGEST_NAME)).collect::<Vec<_>>().join(", ");
        let person = |one: &PimdirAddress| Person {
            name: one.name.as_deref().map(|name| short_line(name, LONGEST_NAME)).unwrap_or_default(),
            address: one.address.clone(),
        };
        let written = matches!(folder, Role::Sent | Role::Drafts);
        let known = all.iter().filter(|one| written && is_address(&one.address)).map(person).collect();
        let subject = mail.as_ref().map(|mail| short_line(&mail.subject, LONGEST_SUBJECT)).unwrap_or_default();
        let date = mail.as_ref().and_then(|mail| mail.date.as_deref()?.parse::<Timestamp>().ok());
        let others = all.iter().chain(mail.as_ref().map(|mail| &*mail.cc).unwrap_or_default());
        let others = others.take(MOST_SEARCHED).map(|one| match name(one) {
            name if name == one.address => one.address.clone(),
            name => format!("{} {}", short_line(name, LONGEST_NAME), one.address),
        });
        let others: Vec<String> = others.collect();
        let author = format!("{} {}", from.name, from.address);
        let searched = searched(&author, others.iter().map(String::as_str), &subject);
        let preview = object.as_ref().and_then(|object| previews.known().get(object.as_str()).map(|p| p.to_string()));
        let key = threads::key(mail.as_ref().and_then(|mail| mail.message_id.as_deref()).unwrap_or(link.as_str()));
        let answers = mail.as_ref().map(|mail| &*mail.in_reply_to).unwrap_or_default();
        let answers = answers.iter().take(MOST_ANSWERED).map(|id| threads::key(id)).collect();
        let summary = Summary {
            id: MailId { account, local: id(seq, collection) },
            folder,
            from,
            to,
            subject,
            preview: preview.unwrap_or_default(),
            date: date.map_or(0, Timestamp::as_second),
            seen: flags.contains(SEEN),
            starred: flags.contains(STARRED),
            attached: mail.and_then(|mail| mail.attachment).unwrap_or_default(),
            thread: key,
        };
        let flags = Arc::new(flags);
        Self { seq, link, still: None, summary: Arc::new(summary), flags, object, to: known, searched, key, answers }
    }
}

impl State {
    /// Reads the store again if it changed. Before the first exchange there
    /// is none, and nothing in it.
    fn update(&mut self, home: &Home, previews: &Previews) -> Result<(), Error> {
        if self.reader.is_none() {
            match PimdirReader::open(home.store()) {
                Ok(reader) => self.reader = Some(reader.with_pending()),
                Err(PimdirError::Uncreated) => return Ok(()),
                Err(_) if !home.store().join("pimdir.db").exists() => return Ok(()),
                Err(error) => return Err(told(error)),
            }
        }
        let is_first = self.stamp.is_none();
        if is_first
            && let Some(Kept { changes, collections, queue, folders }) = kept::open(&home.data, home.number, previews)
        {
            // Never what the store tells now: it is always looked at.
            let (previews, moves, moved) = (previews.known().len(), u64::MAX, HashSet::new());
            self.stamp = Some(Stamp { changes, collections, queue, previews, moves, moved });
            self.folders = folders;
        }
        let Some(reader) = &self.reader else { return Ok(()) };
        let queue = reader.list_pending_actions().map_err(told)?;
        let changes = reader.change_cursor().map_err(told)?;
        let collections = match &self.stamp {
            Some(stamp) if stamp.changes == changes => stamp.collections.clone(),
            _ => collections(reader)?.into_iter().map(|one| (one.id, one.name, one.role)).collect(),
        };
        let mut stamp = Stamp {
            changes,
            collections,
            queue: queue.iter().map(|one| (one.id, touched(&one.action, &one.collection))).collect(),
            previews: previews.known().len(),
            moves: self.moves.version,
            moved: self.moves.all().iter().map(|one| (one.seq, one.goal().to_owned())).collect(),
        };
        if self.stamp.as_ref() == Some(&stamp) {
            return Ok(());
        }
        let returning = self.returning();
        // Cut by an error, it would be half done.
        let before = self.stamp.take();
        let changed = match &before {
            Some(before) => self.changed(before, &stamp)?,
            None => None,
        };
        let mut is_whole = false;
        if let (Some(before), Some(changed)) = (&before, changed) {
            self.read_again(&changed, home, previews)?;
            self.unkept = self.unkept.saturating_add(changed.len());
            if before.changes.purges != stamp.changes.purges && !self.forget_gone(&stamp)? {
                stamp.changes.purges = before.changes.purges;
            }
            // An error in what was kept must not last.
            is_whole = !self.has_emptied(&stamp) && (!is_first || self.has_as_many()?);
            if is_whole && before.previews != stamp.previews {
                self.show_previews(previews);
            }
        }
        if !is_whole && let Some(reader) = &self.reader {
            self.folders = read_all(reader, home, previews)?;
            self.unkept = usize::MAX;
        }
        for one in self.moves.all() {
            show_moved(&mut self.folders, one);
        }
        for (goal, mail) in returning {
            keep_shown(&mut self.folders, &goal, mail);
        }
        join(&mut self.folders);
        self.stamp = Some(stamp);
        Ok(())
    }

    /// The mails that Gmail moved, or is moving, where the person no longer
    /// wants them, as they show now, and the folder to show each in. The
    /// reception takes a mail out of a folder before it puts it in the other
    /// one: for a while the store has it nowhere.
    fn returning(&self) -> Vec<(String, Mail)> {
        let returning = self.moves.all().iter().filter(|one| one.then.is_some());
        let shown = returning.filter_map(|one| {
            let is_goal = |folder: &&Mails| folder.collection == one.goal();
            let folders = self.folders.iter().filter(is_goal).chain(&self.folders);
            let mail = folders.flat_map(|folder| &folder.mails).find(|mail| mail.seq == one.seq)?;
            Some((one.goal().to_owned(), Mail { still: Some(one.to.clone()), ..mail.clone() }))
        });
        shown.collect()
    }

    /// The mails to read again since `before`; nothing when all of them are.
    fn changed(&self, before: &Stamp, now: &Stamp) -> Result<Option<HashSet<Placed>>, Error> {
        let Some(reader) = &self.reader else { return Ok(None) };
        let (then, since) = (&before.changes, before.changes.changed);
        let same = |one: &PimdirChangeCursor| (one.store_id.clone(), one.incarnation);
        if same(then) != same(&now.changes) || since > now.changes.changed || before.collections != now.collections {
            return Ok(None);
        }
        let few = FEW.max(self.folders.iter().map(|folder| folder.mails.len()).sum::<usize>() / PART);
        let mut items = reader.items_changed_since(since, few + 1).map_err(told)?;
        if items.len() > few {
            return Ok(None);
        }
        // Attachments are in a collection of their own, and Gmail repeats each
        // mail in one that is left out.
        let is_shown =
            |id: &str| now.collections.iter().any(|(known, _, role)| known == id && !repeats(role.as_deref()));
        items.retain(|item| is_shown(&item.collection));
        let mut changed: HashSet<Placed> = items.into_iter().map(|item| (item.seq, item.collection)).collect();
        let (gone, new) = (before.queue.iter(), now.queue.iter());
        let gone = gone.filter(|(id, _)| !now.queue.contains_key(id));
        for (_, touched) in gone.chain(new.filter(|(id, _)| !before.queue.contains_key(id))) {
            let Some(touched) = touched else { return Ok(None) };
            changed.extend(touched.iter().cloned());
        }
        // Another folder shows the same mail when it left it without a word, or
        // when it is on its way there.
        let seqs: HashSet<i64> = changed.iter().map(|(seq, _)| *seq).collect();
        for folder in &self.folders {
            let here = folder.mails.iter().filter(|mail| seqs.contains(&mail.seq));
            changed.extend(here.map(|mail| (mail.seq, folder.collection.clone())));
        }
        // A move shows in every folder: once it is over or goes elsewhere, and
        // when the mail changed meanwhile. A new one only has to be shown.
        let over = before.moved.difference(&now.moved).map(|(seq, _)| *seq);
        let going = now.moved.iter().map(|(seq, _)| *seq).filter(|seq| seqs.contains(seq));
        for seq in over.chain(going).collect::<HashSet<_>>() {
            changed.extend(self.folders.iter().map(|folder| (seq, folder.collection.clone())));
        }
        // A folder that was empty has to find its place.
        let known = |collection: &str| self.folders.iter().any(|folder| folder.collection == collection);
        let is_known = changed.len() <= few && changed.iter().all(|(_, collection)| known(collection));
        Ok(is_known.then_some(changed))
    }

    fn read_again(&mut self, changed: &HashSet<Placed>, home: &Home, previews: &Previews) -> Result<(), Error> {
        let Some(reader) = &self.reader else { return Ok(()) };
        for folder in &mut self.folders {
            let mut read = HashMap::new();
            for (seq, collection) in changed.iter().filter(|(_, collection)| *collection == folder.collection) {
                let item = reader.get_item(collection, *seq).map_err(told)?;
                read.insert(*seq, item.map(|item| Mail::new(item, home.number, folder.role, collection, previews)));
            }
            if read.is_empty() {
                continue;
            }
            folder.mails.retain_mut(|mail| match read.remove(&mail.seq) {
                Some(Some(new)) => {
                    *mail = new;
                    true
                }
                Some(None) => false,
                None => true,
            });
            folder.mails.extend(read.into_values().flatten());
        }
        Ok(())
    }

    /// Whether a folder of Outlook lost its last mail: it no longer shows.
    fn has_emptied(&self, now: &Stamp) -> bool {
        let is_hidden = |id: &str| {
            now.collections.iter().any(|(known, name, role)| known == id && is_aside(name, role.as_deref(), true))
        };
        self.folders.iter().any(|folder| folder.mails.is_empty() && is_hidden(&folder.collection))
    }

    /// Whether each folder has as many mails as in the store.
    fn has_as_many(&self) -> Result<bool, Error> {
        let Some(reader) = &self.reader else { return Ok(false) };
        for folder in &self.folders {
            if reader.count_items(&folder.collection).map_err(told)? != folder.mails.len() as u64 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Takes out the mails that left the store and that it does not tell among
    /// its changes: it only counts them. Once those are read, a folder with as
    /// many mails as the store has the same ones. Whether that is sure: not
    /// when the store changed meanwhile, and it is looked at again next time.
    fn forget_gone(&mut self, now: &Stamp) -> Result<bool, Error> {
        let Some(reader) = &self.reader else { return Ok(false) };
        for folder in &mut self.folders {
            if reader.count_items(&folder.collection).map_err(told)? != folder.mails.len() as u64 {
                let there = reader.list_items(&folder.collection, None, ALL).map_err(told)?;
                let there: HashSet<i64> = there.iter().map(|item| item.seq).collect();
                folder.mails.retain(|mail| there.contains(&mail.seq));
            }
        }
        Ok(reader.change_cursor().map_err(told)? == now.changes)
    }

    /// Gives their first words to the mails that did not have them.
    fn show_previews(&mut self, previews: &Previews) {
        let known = previews.known();
        for mail in self.folders.iter_mut().flat_map(|folder| &mut folder.mails) {
            let words = mail.object.as_ref().filter(|_| mail.summary.preview.is_empty());
            if let Some(words) = words.and_then(|object| known.get(object.as_str())).filter(|words| !words.is_empty()) {
                mail.summary = Arc::new(Summary { preview: words.to_string(), ..(*mail.summary).clone() });
            }
        }
    }

    /// What to keep of the lists for the next start, when enough changed.
    /// Nothing while Gmail moves a mail: they already show it moved.
    fn lists_to_keep(&mut self) -> Option<Vec<u8>> {
        let stamp = self.stamp.as_ref().filter(|stamp| stamp.moved.is_empty())?;
        let is_worth_it = self.unkept > UNKEPT && self.folders.iter().any(|folder| !folder.mails.is_empty());
        let text =
            is_worth_it.then(|| kept::text(&stamp.changes, &stamp.collections, &stamp.queue, &self.folders))?.ok()?;
        self.unkept = 0;
        Some(text)
    }

    fn folder(&self, role: Role) -> Option<&Mails> {
        self.folders.iter().find(|folder| folder.role == role)
    }

    fn find(&self, id: &str) -> Result<(&Mails, &Mail), Error> {
        let (seq, collection) = split(id)?;
        let folder = self.folders.iter().find(|folder| folder.collection == collection).ok_or(Error::Missing)?;
        Ok((folder, folder.mails.iter().find(|mail| mail.seq == seq).ok_or(Error::Missing)?))
    }

    /// Those a mail is copied to, then those it is copied to unseen by the
    /// others: their names, and their addresses for a draft, to be sent. Then
    /// the addresses it went to, and was copied to.
    fn copies(&self, id: &str) -> Result<([String; 2], [Vec<String>; 2]), Error> {
        let (folder, mail) = self.find(id)?;
        let Some(reader) = &self.reader else { return Ok(Default::default()) };
        let place = mail.still.as_deref().unwrap_or(&folder.collection);
        let summary = reader.get_item(place, mail.seq).map_err(told)?.and_then(|item| item.summary);
        let Some(PimdirSummary::Mail(summary)) = summary else { return Ok(Default::default()) };
        let is_draft = folder.role == Role::Drafts;
        let told =
            |one: &PimdirAddress| if is_draft { one.address.clone() } else { short_line(name(one), LONGEST_NAME) };
        let copies = [&summary.cc, &summary.bcc].map(|all| all.iter().map(told).collect::<Vec<_>>().join(", "));
        let addresses = |all: &Vec<PimdirAddress>| all.iter().map(|one| one.address.clone()).collect();
        Ok((copies, [&summary.to, &summary.cc].map(addresses)))
    }

    /// The number Gmail gave a mail in this folder.
    fn uid(&self, folder: &str, link: &PimdirLinkId) -> Result<Option<String>, Error> {
        let Some(reader) = &self.reader else { return Ok(None) };
        let bindings = reader.item_bindings(folder, link.as_str()).map_err(told)?;
        Ok(bindings.into_values().find(|binding| binding.base.is_some()).map(|binding| binding.handle.0))
    }

    /// Forgets the moves the last reception showed done, and those of mails
    /// no longer there. One to go elsewhere since is to be asked from where it
    /// is, once `is_received` tells where. Answers how many Gmail left undone.
    fn settle_moves(&mut self, is_received: bool) -> Result<usize, Error> {
        let mut settled = HashMap::new();
        let mut left = 0;
        for one in self.moves.all() {
            let Some(reader) = &self.reader else { return Ok(0) };
            let there = match reader.get_item(&one.from, one.seq).map_err(told)? {
                Some(item) => self.uid(&one.from, &item.link_id)?.as_ref() == Some(&one.uid),
                None => false,
            };
            let next = match (there, &one.then) {
                (true, None) => {
                    left += usize::from(one.asked);
                    continue;
                }
                (true, Some(_)) if !is_received => continue,
                (true, Some(_)) => one.clone().stayed(),
                (false, None) => None,
                (false, Some(_)) => {
                    let mail = reader.get_item(&one.to, one.seq).map_err(told)?;
                    let uid = mail.map(|mail| self.uid(&one.to, &mail.link_id)).transpose()?.flatten();
                    if uid.is_none() && !is_received {
                        continue;
                    }
                    // It stays where Gmail put it, and that is told.
                    left += usize::from(uid.is_none());
                    uid.and_then(|uid| one.clone().arrived(uid))
                }
            };
            settled.insert((one.seq, one.from.clone(), one.uid.clone()), next);
        }
        self.moves.replace(|one| match settled.remove(&(one.seq, one.from.clone(), one.uid.clone())) {
            Some(next) => next,
            None => Some(one),
        })?;
        Ok(left)
    }
}

/// Shows a mail where it goes, before the store has it there.
fn show_moved(folders: &mut [Mails], one: &Move) {
    let goal = one.goal();
    // Gmail may have moved it already, where the person no longer wants it.
    let there = [&one.from, &one.to].into_iter().take(1 + usize::from(one.then.is_some())).find(|place| {
        folders.iter().any(|folder| folder.collection == **place && folder.mails.iter().any(|mail| mail.seq == one.seq))
    });
    let Some(place) = there.filter(|place| *place != goal) else { return };
    let Some(from) = folders.iter_mut().find(|folder| folder.collection == *place) else { return };
    let Some(at) = from.mails.iter().position(|mail| mail.seq == one.seq) else { return };
    let mut mail = from.mails.remove(at);
    // Gmail then takes it out of all its labels.
    if folders.iter().any(|folder| folder.collection == goal && matches!(folder.role, Role::Trash | Role::Spam)) {
        for folder in folders.iter_mut().filter(|folder| folder.collection != goal) {
            folder.mails.retain(|mail| mail.seq != one.seq);
        }
    }
    let Some(to) = folders.iter_mut().find(|folder| folder.collection == goal) else { return };
    if to.mails.iter().any(|mail| mail.seq == one.seq) {
        return;
    }
    let id = MailId { account: mail.summary.id.account, local: id(one.seq, goal) };
    let summary = Summary { id, folder: to.role, ..(*mail.summary).clone() };
    (mail.summary, mail.still) = (Arc::new(summary), Some(place.clone()));
    to.mails.push(mail);
}

/// Shows a mail in this folder as it was last seen, unless it is there. It may
/// be in others: they are its labels.
fn keep_shown(folders: &mut [Mails], goal: &str, mut mail: Mail) {
    let Some(folder) = folders.iter_mut().find(|folder| folder.collection == goal) else { return };
    if folder.mails.iter().any(|known| known.seq == mail.seq) {
        return;
    }
    let id = MailId { account: mail.summary.id.account, local: id(mail.seq, goal) };
    mail.summary = Arc::new(Summary { id, folder: folder.role, ..(*mail.summary).clone() });
    folder.mails.push(mail);
}

impl Store {
    pub fn open(home: Home, account: Account) -> Result<Self, Error> {
        // An agent has it for the time of a change. Beyond, it is another
        // window: they lived together before.
        let start = Instant::now();
        let mut held = asks::take(&home)?;
        while held.is_none() && start.elapsed() < AGENT {
            sleep(Duration::from_millis(100));
            held = asks::take(&home)?;
        }
        Self::open_with(home, account, held)
    }

    /// The same for an agent: nothing when another program has it.
    pub fn open_alone(home: Home, account: Account) -> Result<Option<Self>, Error> {
        let Some(held) = asks::take(&home)? else { return Ok(None) };
        Self::open_with(home, account, Some(held)).map(Some)
    }

    fn open_with(home: Home, account: Account, held: Option<fs::File>) -> Result<Self, Error> {
        account.write_configs(&home)?;
        let recent = AtomicU32::new(Period::of(&home.common()).recent());
        let previews = Previews::open(home.data.join(previews::FILE));
        let drafts = Drafts::open(home.data.join(drafts::FILE), home.number)?;
        let moves = Moves::open(home.data.join(moves::FILE))?;
        let requests = Requests::open(home.data.join(requests::FILE), home.number)?;
        let state = State {
            reader: None,
            stamp: None,
            folders: Vec::new(),
            unkept: 0,
            drafts,
            queued: HashMap::new(),
            moves,
            untold: HashSet::new(),
        };
        Ok(Self {
            home,
            account: RwLock::new(account),
            renewing: AtomicBool::new(false),
            wanted: Arc::default(),
            listens: AtomicBool::new(false),
            ear: Mutex::new(None),
            state: Mutex::new(state),
            requests: Mutex::new(requests),
            previews,
            exchange: Mutex::new(Vec::new()),
            watched: Mutex::new(None),
            kept: Mutex::new(None),
            recent,
            lock: Mutex::new(held),
            removed: AtomicBool::new(false),
        })
    }

    /// The name of the file of drafts that could not be understood, now aside.
    pub fn drafts_aside(&self) -> Option<String> {
        lock(&self.state).drafts.aside.clone()
    }

    /// Where the files are that go with its drafts.
    pub fn joined(&self) -> Vec<PathBuf> {
        lock(&self.state).drafts.files().map(|file| file.path.clone()).collect()
    }

    pub(crate) fn home(&self) -> &Home {
        &self.home
    }

    /// The id of a mail that Himalaya names by its mailbox and its number.
    pub(crate) fn named(&self, mailbox: &str, number: &str) -> Result<MailId, Error> {
        let state = self.state()?;
        let known = || state.folders.iter().map(|folder| &*folder.collection).collect::<Vec<_>>().join(", ");
        let short = |name: &str| name.rsplit('/').next().unwrap_or(name).to_lowercase();
        let find = |same: &dyn Fn(&str) -> bool| state.folders.iter().find(|folder| same(&folder.collection));
        let folder = find(&|name| name == mailbox).or_else(|| find(&|name| short(name) == mailbox.to_lowercase()));
        let folder = folder.ok_or_else(|| Error::Refused(told::no_folder(mailbox, &known())))?;
        let missing = || Error::Refused(told::no_mail(mailbox, number));
        let local = id(number.trim().parse().map_err(|_| missing())?, &folder.collection);
        state.find(&local).map_err(|_| missing())?;
        Ok(self.id(&local))
    }

    /// Has the window receive the new mails now, see [`Mailbox::is_wanted`].
    pub(crate) fn want(&self) {
        self.wanted.store(true, Ordering::Relaxed);
    }

    /// Has the server tell of the new mails as they come, from the next whole
    /// exchange that goes well. For the window: an agent does not stay.
    pub fn listen(&self) {
        self.listens.store(true, Ordering::Relaxed);
    }

    /// Starts to listen, unless it does. Without it, the window asks each
    /// minute.
    fn keep_listening(&self) {
        if !self.listens.load(Ordering::Relaxed) {
            return;
        }
        let mut ear = lock(&self.ear);
        if ear.as_mut().is_some_and(Ear::is_alive) {
            return;
        }
        *ear = Ear::start(&self.home, self.wanted.clone())
            .inspect_err(|error| self.home.log("ecoute", &error.to_string()))
            .ok();
    }

    fn stop_listening(&self) {
        *lock(&self.ear) = None;
    }

    /// Puts what an agent wrote among the drafts.
    pub(crate) fn save_of_agent(&self, draft: Draft) -> Result<String, Error> {
        let answers = draft.answers.clone();
        let id = self.own()?.drafts.save_of_agent(draft, Timestamp::now().as_second())?;
        if let Some(answers) = answers {
            let _ = self.follow(&id, &answers);
        }
        Ok(id)
    }

    /// Has the person see what an agent wants to send, before it leaves.
    /// Answers the id of its request.
    pub(crate) fn request(&self, draft: Draft) -> Result<String, Error> {
        // The addresses alone: a name could pass for another one.
        let to = recipients(&draft.to)?.join(", ");
        self.asked()?.add(Draft { to, ..draft }, Timestamp::now())
    }

    /// Tells the agent what became of its mail.
    fn mark(&self, entry: &Entry, state: requests::State) {
        if let Some(id) = &entry.request {
            // It may be a draft since, that the person sent again.
            let mut requests = lock(&self.requests);
            let _ = requests
                .mark(id, requests::State::Accepte, state)
                .or_else(|_| requests.mark(id, requests::State::Echec, state));
        }
    }

    pub(crate) fn drop_of_agent(&self, id: &str) -> Result<(), Error> {
        self.own()?.drafts.drop_of_agent(id)
    }

    pub fn account(&self) -> RwLockReadGuard<'_, Account> {
        self.account.read().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Has `connect` give the access to the same mailbox again. What is here
    /// stays, and an access that still worked is kept if this one fails.
    pub fn renew(&self, connect: impl FnOnce(&Home) -> Result<Account, Error>) -> Result<(), Error> {
        self.renewing.store(true, Ordering::Relaxed);
        let _alone = lock(&self.exchange);
        // The next exchange listens again, with the new access.
        self.stop_listening();
        let outcome = connect(&self.home).and_then(|account| {
            account.write_configs(&self.home)?;
            *self.account.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = account;
            Ok(())
        });
        self.renewing.store(false, Ordering::Relaxed);
        outcome
    }

    fn id(&self, local: &str) -> MailId {
        MailId { account: self.home.number, local: local.to_owned() }
    }

    /// Takes the account off this computer. See [`Account::forget`].
    pub fn forget(&self) -> Result<(), Error> {
        let _alone = lock(&self.exchange);
        self.stop_listening();
        let mut state = lock(&self.state);
        self.removed.store(true, Ordering::Relaxed);
        // Its files are open until then.
        (state.reader, state.stamp, state.folders) = (None, None, Vec::new());
        let outcome = Account::forget(&self.home);
        *lock(&self.lock) = None;
        outcome
    }

    /// The state, its drafts and its moves being those of the files. An agent
    /// may still have been at work as the window opened: until it is done, what
    /// it writes is read again, and nothing of it is lost.
    fn own(&self) -> Result<MutexGuard<'_, State>, Error> {
        let mut state = lock(&self.state);
        if self.removed.load(Ordering::Relaxed) {
            return Err(Error::Missing);
        }
        let mut held = lock(&self.lock);
        if held.is_none() {
            *held = asks::take(&self.home)?;
            state.drafts.read_again()?;
            state.moves.read_again()?;
            lock(&self.requests).read_again()?;
        }
        drop(held);
        Ok(state)
    }

    /// The mails that agents ask to send, those of the file.
    fn asked(&self) -> Result<MutexGuard<'_, Requests>, Error> {
        drop(self.own()?);
        Ok(lock(&self.requests))
    }

    /// The state, as the store is now.
    fn state(&self) -> Result<MutexGuard<'_, State>, Error> {
        let mut state = self.own()?;
        state.update(&self.home, &self.previews)?;
        Ok(state)
    }

    fn queue(&self) -> Result<PimdirProducer, Error> {
        Ok(PimdirProducer::open(self.home.store(), PRODUCER).map_err(told)?.for_account(NAME))
    }

    fn enqueue(&self, collection: &str, action: &PimdirAction) -> Result<PimdirActionHandle, Error> {
        self.queue()?.enqueue(collection, action, None).map(|queued| queued.handle).map_err(told)
    }

    /// Withdraws an action not applied yet. Whether it could.
    fn withdraw(&self, state: &State, action: &PimdirActionHandle) -> Result<bool, Error> {
        let Some(reader) = &state.reader else { return Ok(false) };
        if !matches!(reader.action_status(action).map_err(told)?, PimdirActionStatus::Pending { .. }) {
            return Ok(false);
        }
        let config = self.home.himalaya_config();
        let cancel = ["pimdir", "queue", "cancel", "--yes", &action.to_string()];
        Ok(tools::call(&self.home.tools.himalaya, &config, &cancel)?.code == 0)
    }

    /// The same as `withdraw` where there may be many, by `owner` once the
    /// store is open. Not while an exchange has it.
    fn drop_action(
        &self,
        state: &State,
        owner: &mut Option<PimdirStore>,
        action: PimdirActionHandle,
    ) -> Result<bool, Error> {
        let Some(reader) = &state.reader else { return Ok(false) };
        if !matches!(reader.action_status(&action).map_err(told)?, PimdirActionStatus::Pending { .. }) {
            return Ok(false);
        }
        if owner.is_none() {
            *owner = match PimdirStore::open_current(self.home.store()) {
                Ok(store) => Some(store),
                Err(PimdirError::Owned(_)) => return Ok(false),
                Err(error) => return Err(told(error)),
            };
        }
        owner.as_mut().map_or(Ok(false), |owner| owner.drop_action(action).map_err(told))
    }

    /// The same as `state_for` for many mails: one exchange tells of them all.
    fn state_for_all<'a>(&self, mut ids: impl Iterator<Item = &'a str>) -> Result<MutexGuard<'_, State>, Error> {
        let state = self.state()?;
        let asked: HashSet<_> =
            state.moves.all().iter().filter(|one| one.asked).map(|one| (one.seq, one.goal().to_owned())).collect();
        let awaited = ids.find(|id| split(id).is_ok_and(|(seq, to)| asked.contains(&(seq, to.to_owned()))));
        let Some(id) = awaited.filter(|_| !asked.is_empty()) else { return Ok(state) };
        drop(state);
        self.state_for(id)
    }

    /// The state, once no answer of Gmail about this mail is awaited.
    fn state_for(&self, id: &str) -> Result<MutexGuard<'_, State>, Error> {
        let asked = |state: &State| {
            split(id).is_ok_and(|(seq, folder)| state.moves.to(seq, folder).is_some_and(|one| one.asked))
        };
        let state = self.state()?;
        if !asked(&state) {
            return Ok(state);
        }
        drop(state);
        // The exchange under way tells; one cut short is done again.
        let _alone = lock(&self.exchange);
        let state = self.state()?;
        if !asked(&state) {
            return Ok(state);
        }
        drop(state);
        self.hold_others()?;
        let answer = self.sync_mails(&["--accept-absences"], self.recent(), &mut Reached::of(&self.home))?;
        let mut state = self.state()?;
        state.settle_moves(matches!(answer.code, 0 | 3))?;
        state.update(&self.home, &self.previews)?;
        if asked(&state) { Err(Error::Offline) } else { Ok(state) }
    }

    /// Has Gmail move a mail at the next exchange.
    fn relocate(&self, state: &mut State, id: &str, to: &str) -> Result<(), Error> {
        let (seq, place) = split(id)?;
        if let Some(one) = state.moves.to(seq, place).filter(|one| one.asked).cloned() {
            return state.moves.redirect(&one, to);
        }
        let (folder, mail) = state.find(id)?;
        if mail.still.is_some() {
            let one = state.moves.to(mail.seq, &folder.collection).cloned().ok_or(Error::Missing)?;
            return state.moves.redirect(&one, to);
        }
        let (seq, from) = (mail.seq, folder.collection.clone());
        let uid = state.uid(&from, &mail.link)?.ok_or(Error::Missing)?;
        state.moves.add(Move { seq, from, to: to.to_owned(), uid, asked: false, then: None })
    }

    /// Asks Gmail the moves that wait. Answers how many it refused.
    fn move_there(&self) -> Result<usize, Error> {
        let mut state = self.state()?;
        state.settle_moves(false)?;
        if state.moves.all().is_empty() {
            return Ok(0);
        }
        // A mail leaves with the changes made to it before.
        let reader = state.reader.as_ref().ok_or(Error::Missing)?;
        let changed = reader.list_pending_actions().map_err(told)?.iter().any(|queued| {
            let PimdirAction::SetFlags { seq, .. } = &queued.action else { return false };
            state.moves.all().iter().any(|one| one.seq == *seq && one.from == queued.collection)
        });
        if changed {
            drop(state);
            let answer = self.sync_mails(&[], self.recent(), &mut Reached::of(&self.home))?;
            if !matches!(answer.code, 0 | 3) {
                self.home.log("echange", &answer.reason());
                return Err(self.account().failure(&self.home, &answer.reason()));
            }
            state = self.state()?;
        }
        let groups = state.moves.ask()?;
        drop(state);
        let mut refused = 0;
        let groups = groups.iter().flat_map(|(route, uids)| uids.chunks(ASKED_AT_ONCE).map(move |uids| (route, uids)));
        for (route, uids) in groups {
            match google::relocate(&self.home, &self.account().address, &route.0, &route.1, uids) {
                Ok(true) => {}
                Ok(false) => {
                    refused += uids.len();
                    self.own()?.moves.refused(route, uids)?;
                }
                Err(error) => {
                    self.own()?.moves.wait(route)?;
                    return Err(error);
                }
            }
        }
        Ok(refused)
    }

    /// Tells Gmail at once the flags changed here, whatever the age of the mails,
    /// when nothing else waits. Whether it did: if not, the exchange does it.
    fn tell_flags(&self) -> Result<bool, Error> {
        if !self.account().is_gmail() {
            return Ok(false);
        }
        let mut state = self.state()?;
        let Some(reader) = &state.reader else { return Ok(false) };
        let queued = reader.list_pending_actions().map_err(told)?;
        if queued.is_empty() || queued.len() > FEW || !state.moves.all().is_empty() {
            return Ok(false);
        }
        // The last word about a mail is the one that counts.
        let mut last = BTreeMap::new();
        for one in &queued {
            let PimdirAction::SetFlags { seq, flags, base: Some(base) } = &one.action else { return Ok(false) };
            let (Some(flags), Some(base)) = (flags.known(), base.known()) else { return Ok(false) };
            for flag in flags.symmetric_difference(base) {
                last.insert((*seq, flag.clone()), flags.contains(flag));
            }
        }
        // Gmail has one set of flags for a mail, in all its folders: so has the
        // store, which would learn it an hour later for an old mail.
        let mut folders: BTreeSet<String> = queued.into_iter().map(|one| one.collection).collect();
        let mut actions = Vec::new();
        for ((seq, flag), on) in last {
            for folder in &state.folders {
                let Some(mail) = folder.mails.iter().find(|mail| mail.seq == seq) else { continue };
                actions.extend(Self::flagged(&folder.collection, mail, &[(&flag, on)]));
                folders.insert(folder.collection.clone());
            }
            state.untold.insert(seq);
        }
        self.enqueue_all(actions)?;
        drop(state);
        let folders: Vec<_> = folders.into_iter().collect();
        match flags::tell(&self.home, &self.account().address, &folders) {
            Ok(done) => {
                if done {
                    lock(&self.state).untold.clear();
                }
                Ok(done)
            }
            // The exchange would wait in vain as well.
            Err(error @ (Error::Offline | Error::SignIn)) => Err(error),
            Err(error) => {
                self.home.log("drapeaux", &error.to_string());
                Ok(false)
            }
        }
    }

    /// The same for an agent, which then has no reception to wait for.
    pub(crate) fn tell_flags_alone(&self) -> Result<bool, Error> {
        let _alone = lock(&self.exchange);
        self.hold_others()?;
        self.tell_flags()
    }

    /// What gives a mail these flags, if it has not them already.
    fn flagged(collection: &str, mail: &Mail, flags: &[(&str, bool)]) -> Option<(String, PimdirAction)> {
        let before = known(&mail.flags);
        let mut now = before.clone();
        for (flag, on) in flags {
            if *on {
                now.insert((*flag).to_owned())
            } else {
                now.remove(*flag)
            };
        }
        if now == before {
            return None;
        }
        let base = (!mail.flags.is_unknown()).then(|| (*mail.flags).clone());
        let action = PimdirAction::SetFlags { seq: mail.seq, flags: PimdirFlags::Known(now), base };
        Some((mail.still.as_deref().unwrap_or(collection).to_owned(), action))
    }

    /// Puts actions in the queue, all of them or none.
    fn enqueue_all(&self, actions: Vec<(String, PimdirAction)>) -> Result<Vec<PimdirActionHandle>, Error> {
        if actions.is_empty() {
            return Ok(Vec::new());
        }
        let all: Vec<_> =
            actions.iter().map(|(collection, action)| PimdirEnqueue::new(collection, action.clone())).collect();
        let queued = self.queue()?.enqueue_batch(&all).map_err(told)?;
        Ok(queued.into_iter().map(|one| one.handle).collect())
    }

    /// Makes a change to one mail, but for the actions to put in the queue.
    fn change_one(
        &self,
        state: &mut State,
        id: &str,
        change: Change,
        actions: &mut Vec<(String, PimdirAction)>,
    ) -> Result<Before, Error> {
        if is_draft(id) {
            return match change {
                Change::Seen(_) => state.drafts.change(id, None, None),
                Change::Starred(starred) => state.drafts.change(id, Some(starred), None),
                Change::Move(Role::Trash) => state.drafts.change(id, None, Some(true)),
                Change::Move(_) => Err(Error::Refused("Un brouillon ne se range pas.".into())),
            };
        }
        // Out of the trash of Gmail a mail goes back to a single folder, and
        // keeps its labels: deleted from the inbox, it finds both again.
        let received = match (change, state.find(id)?.0.role) {
            (Change::Move(Role::Trash), Role::Own(_)) if self.account().is_gmail() => state.folder(Role::Inbox),
            _ => None,
        };
        let received = received.map(|inbox| self::id(split(id).map_or(0, |(seq, _)| seq), &inbox.collection));
        let received = received.filter(|id| state.find(id).is_ok());
        let id = received.as_deref().unwrap_or(id);
        let (folder, mail) = state.find(id)?;
        let Summary { seen, starred, .. } = *mail.summary;
        let mut before = Before { id: self.id(id), now: self.id(id), folder: folder.role, seen, starred };
        match change {
            Change::Seen(seen) => actions.extend(Self::flagged(&folder.collection, mail, &[(SEEN, seen)])),
            Change::Starred(starred) => actions.extend(Self::flagged(&folder.collection, mail, &[(STARRED, starred)])),
            // Gmail would take the label off, wherever else the mail is.
            Change::Move(role) if role != Role::Trash && matches!(folder.role, Role::Own(_)) => {
                return Err(Error::Refused("Ce mail est déjà rangé dans un dossier.".into()));
            }
            Change::Move(role) => {
                let to = state.folder(role).ok_or_else(|| {
                    let name = if role == Role::Archive { "d'archives" } else { "pour ça" };
                    Error::Refused(format!("Cette boîte mail n'a pas de dossier {name}."))
                })?;
                if to.collection == folder.collection {
                    return Ok(before);
                }
                if self.account().is_gmail() {
                    let to = to.collection.clone();
                    before.now = self.id(&self::id(mail.seq, &to));
                    self.relocate(state, id, &to)?;
                } else {
                    let action = PimdirAction::Move { seq: mail.seq, to: to.collection.as_str().into() };
                    before.now = self.id(&self::id(mail.seq, &to.collection));
                    actions.push((folder.collection.clone(), action));
                }
            }
        }
        Ok(before)
    }

    /// The mail as it leaves, built by Himalaya.
    fn compose(&self, draft: &Draft, thread: Option<String>) -> Result<Vec<u8>, Error> {
        // One of its own: an agent may send at the same time.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let text = self.home.data.join(format!("envoi-{}-{number}.txt", std::process::id()));
        fs::write(&text, &draft.body)?;
        // Those in hidden copy are told to the server alone.
        let mut options = Vec::new();
        for (name, line) in [("to", &draft.to), ("cc", &draft.cc)] {
            let all = addresses(line)?;
            if !all.is_empty() {
                options.push(format!("--{name}={}", all.join(", ")));
            }
        }
        let subject = draft.subject.split_whitespace().collect::<Vec<_>>().join(" ");
        options.push(format!("--subject={subject}"));
        options.push(format!("--body-file={}", text.to_string_lossy()));
        options.extend(draft.files.iter().map(|file| format!("--attach={}", file.path.to_string_lossy())));
        let arguments: Vec<&str> =
            ["message", "compose"].into_iter().chain(options.iter().map(String::as_str)).collect();
        let output = tools::command(&self.home.tools.himalaya, &self.home.himalaya_config(), &arguments).output();
        let _ = fs::remove_file(&text);
        let output = output?;
        if !output.status.success() || output.stdout.is_empty() {
            self.home.log("envoi", &String::from_utf8_lossy(&output.stderr));
            return Err(Error::Storage("Le mail n'a pas pu être préparé.".into()));
        }
        let mut message = thread.unwrap_or_default();
        message += &String::from_utf8_lossy(&output.stdout);
        let message = message.replace("\r\n", "\n");
        let message = match rich::html(&draft.body, &draft.bold) {
            Some(page) => laid::with_page(&message, &page)
                .ok_or_else(|| Error::Storage("Le mail n'a pas pu être mis en page.".into()))?,
            None => message,
        };
        Ok(message.replace('\n', "\r\n").into_bytes())
    }

    fn enqueue_mail(&self, saved: &str, draft: Draft, recipients: Vec<String>) -> Result<PimdirActionHandle, Error> {
        let (sent, thread) = {
            let state = self.state()?;
            let sent = state.folder(Role::Sent).or(state.folder(Role::Inbox)).map(|folder| folder.collection.clone());
            let sent =
                sent.ok_or_else(|| Error::Refused("Attends la fin de la première réception, puis renvoie-le.".into()))?;
            (sent, state.drafts.get(saved)?.thread.clone())
        };
        let message = self.compose(&draft, thread)?;
        let mut queue = self.queue()?;
        let submit = PimdirSubmit {
            source: queue.performer(&sent, "mail.submit", None).map_err(told)?,
            from: self.account().address.clone(),
            rcpts: recipients,
            subject: Some(draft.subject),
            copy: (!self.account().files_sent()).then(|| sent.as_str().into()),
        };
        let action = submit.to_action(queue.hash(&message)).map_err(|error| Error::Storage(error.to_string()))?;
        Ok(queue.enqueue_with_body(&sent, &message, |_| action).map_err(told)?.handle)
    }

    fn sync(&self, options: &[&str]) -> Result<Answer, Error> {
        let options = [&["sync"], options].concat();
        Ok(tools::call(&self.home.tools.neverest, &self.home.neverest_config(), &options)?)
    }

    fn period(&self) -> Period {
        Period::of(&self.home.common())
    }

    fn recent(&self) -> (Look, u32) {
        (Look::Recent, self.period().recent())
    }

    /// Exchanges the mails of the last `days`, and of further back when an
    /// older mail was changed here: only then does the store see it changed
    /// there too. The bytes that came are counted in `reached`.
    fn sync_mails(&self, more: &[&str], (look, days): (Look, u32), reached: &mut Reached) -> Result<Answer, Error> {
        if !self.account().is_dated() {
            return self.sync(&[&["--init"], more].concat());
        }
        let now = Timestamp::now();
        let since = floor(days, now);
        let changed = self.oldest_changed()?.map(|date| floor(2, date));
        let since = changed.map_or(since, |changed| changed.min(since)).to_string();
        let answer = self.sync(&[&["--init", "--since", &since], more].concat())?;
        reached.count(look, answer.downloaded(), now);
        reached.keep(&self.home)?;
        Ok(answer)
    }

    /// The date of the oldest mail whose change waits for the server.
    fn oldest_changed(&self) -> Result<Option<Timestamp>, Error> {
        let state = self.state()?;
        let Some(stamp) = &state.stamp else { return Ok(None) };
        let queued = stamp.queue.values().flatten().flatten().map(|(seq, _)| *seq);
        let changed: HashSet<i64> =
            queued.chain(stamp.moved.iter().map(|(seq, _)| *seq)).chain(state.untold.iter().copied()).collect();
        if changed.is_empty() {
            return Ok(None);
        }
        let mails = state.folders.iter().flat_map(|folder| &folder.mails);
        let dates = mails.filter(|mail| changed.contains(&mail.seq) && mail.summary.date != 0);
        Ok(dates.map(|mail| mail.summary.date).min().and_then(|date| Timestamp::from_second(date).ok()))
    }

    /// Takes the mails beyond the period off this computer: the store forgets
    /// them, which is not a deletion, and the server is told nothing. Not while
    /// a change waits, which could be about one of them.
    fn drop_old(&self, period: Period, reached: &mut Reached) -> Result<(), Error> {
        let now = Timestamp::now();
        let Some(days) = period.limit().filter(|_| reached.has_too_many(period, now)) else { return Ok(()) };
        {
            let state = self.state()?;
            let waits = state.stamp.as_ref().is_none_or(|stamp| !stamp.queue.is_empty() || !stamp.moved.is_empty());
            if waits {
                return Ok(());
            }
        }
        // An agent may be receiving: the next exchange does it.
        let mut store = match PimdirStore::open_current(self.home.store()) {
            Ok(store) => store,
            Err(PimdirError::Owned(_)) => return Ok(()),
            Err(error) => return Err(told(error)),
        };
        let before = floor(days, now).to_string();
        let mut dropped = 0;
        for collection in store.list_collections_by_account(Some(NAME)).map_err(told)? {
            dropped += store.evict_before(&collection.id, &before).map_err(told)?.seqs.len();
        }
        if dropped > 0 {
            store.collect_garbage().map_err(told)?;
        }
        reached.dropped(period, now);
        reached.keep(&self.home)
    }

    /// Has the labels of Gmail brought here too, for an account connected
    /// before they were. If its folders change names with its language, what is
    /// left there has to be told again. A failure waits for the next exchange.
    fn learn_labels(&self) -> Result<(), Error> {
        let account = self.account().clone();
        let renamed = {
            let state = self.state()?;
            let collections = match &state.reader {
                Some(reader) => reader.list_collections_by_account(Some(NAME)).map_err(told)?,
                None => Vec::new(),
            };
            collections.iter().any(|one| one.role.as_deref() == Some("all") && account.repeats(&one.name))
        };
        if account.lacks_labels() || renamed {
            match account.learn_folders(&self.home) {
                Ok(account) => *self.account.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = account,
                Err(error) => self.home.log("libelles", &error.to_string()),
            }
        }
        Ok(())
    }

    /// Asks Gmail for the marks of its folders, before an exchange that they may
    /// spare. Nothing when it has to be whole anyway: a change waits here.
    fn watch(&self, days: u32) -> Result<Option<Watch>, Error> {
        let account = self.account().clone();
        if !account.is_gmail() {
            return Ok(None);
        }
        {
            let state = self.state()?;
            let is_told = state.untold.is_empty();
            let is_calm = is_told && state.stamp.as_ref().is_some_and(|stamp| stamp.queue.is_empty());
            if !is_calm || !state.moves.all().is_empty() || !state.drafts.leaving().is_empty() {
                return Ok(None);
            }
        }
        let at = Instant::now();
        let marks = google::marks(&self.home, &account.address);
        Ok(marks.map(|marks| Watch { marks, account, days, at }))
    }

    /// Neverest keeps the mails here when the server suddenly shows a folder
    /// empty, or most of it gone: it may have answered badly. The same answer
    /// twice is believed, or an inbox emptied elsewhere would stay full here.
    /// Only the copies on this computer are at stake.
    fn receive(&self, doubts: &mut Vec<Value>, asked: (Look, u32), reached: &mut Reached) -> Result<Answer, Error> {
        let answer = self.sync_mails(&[], asked, reached)?;
        let doubted = answer.absences();
        if doubted.is_empty() || doubted != *doubts {
            *doubts = doubted;
            return Ok(answer);
        }
        doubts.clear();
        self.sync_mails(&["--accept-absences"], asked, reached)
    }

    /// Makes drafts again of the mails that were leaving, once the service said
    /// that it takes none from here. They would wait for good.
    fn keep_here(&self) -> Result<(), Error> {
        let state = self.state()?;
        for entry in state.drafts.leaving() {
            if let Some(action) = entry.leaving.as_deref().and_then(|row| row.parse().ok()) {
                self.withdraw(&state, &action)?;
            }
        }
        Ok(())
    }

    /// Keeps here, among the drafts, the mails that an agent sent by itself and
    /// that still wait, once the person no longer lets it.
    fn hold_unseen(&self, state: &mut State) -> Result<(), Error> {
        let unseen = state.drafts.leaving().into_iter().filter(|entry| entry.unseen).collect::<Vec<_>>();
        let address = &self.account().address.clone();
        let rights = Rights::open(&self.home.common());
        if unseen.is_empty() || (rights.allows(address, Right::Send) && rights.sending(address) == Sending::Direct) {
            return Ok(());
        }
        for entry in unseen {
            let Some(row) = entry.leaving.as_deref().and_then(|row| row.parse().ok()) else { continue };
            if self.withdraw(state, &row)? {
                state.drafts.set_leaving(&entry.id(), None)?;
            }
        }
        Ok(())
    }

    /// Has a mail leave that an agent may send by itself.
    pub(crate) fn send_of_agent(&self, draft: Draft) -> Result<(), Error> {
        let saved = self.save_of_agent(draft.clone())?;
        let sent = self.send(Some(&saved), draft);
        let mut state = self.own()?;
        match sent {
            Ok(()) => state.drafts.set_unseen(&saved),
            Err(error) => {
                state.drafts.remove(&saved)?;
                Err(error)
            }
        }
    }

    /// Takes out of the queue what another program put there, an agent with
    /// Himalaya: Neverest would do it at once, without the person. A mail to
    /// send becomes a draft, for the person to send or not.
    fn hold_others(&self) -> Result<(), Error> {
        let mut state = self.state()?;
        self.hold_unseen(&mut state)?;
        let Some(reader) = &state.reader else { return Ok(()) };
        let mut queued = reader.list_pending_actions().map_err(told)?;
        queued.retain(|queued| queued.producer != PRODUCER);
        if queued.is_empty() {
            return Ok(());
        }
        let blobs = reader.blobs();
        for queued in queued {
            let draft = match &queued.action {
                PimdirAction::Unknown { kind, payload, object_hash: Some(object) } if kind == SUBMIT => {
                    let to = PimdirSubmit::from_payload(payload).map(|submit| submit.rcpts.join(", "));
                    let subject = PimdirSubmit::from_payload(payload).ok().and_then(|submit| submit.subject);
                    let body = blobs.get(object)?.map(|message| body_text(&message));
                    let (to, subject, body) =
                        (to.unwrap_or_default(), subject.unwrap_or_default(), body.unwrap_or_default());
                    Some(Draft { to, subject, body, ..Draft::default() })
                }
                _ => None,
            };
            if !self.withdraw(&state, &PimdirActionHandle { id: queued.id, store: None })? {
                return Err(Error::Storage("Une action d'un autre programme n'a pas pu être retenue.".into()));
            }
            if let Some(draft) = draft {
                state.drafts.save_of_agent(draft, Timestamp::now().as_second())?;
            }
        }
        Ok(())
    }

    /// Keeps the lists for the next start. It does without if that fails.
    fn keep_lists(&self) -> Result<(), Error> {
        let mut kept = lock(&self.kept);
        if kept.is_some_and(|kept| kept.elapsed() < KEPT_FOR) {
            return Ok(());
        }
        let text = self.state()?.lists_to_keep();
        if let Some(text) = text {
            *kept = Some(Instant::now());
            if let Err(error) = kept::keep(&self.home.data, &text) {
                self.home.log("listes", &error.to_string());
            }
        }
        Ok(())
    }

    /// Looks at what became of the mails that were leaving.
    fn settle(&self) -> Result<Exchange, Error> {
        let mut exchange = Exchange::default();
        let mut state = self.state()?;
        for entry in state.drafts.leaving() {
            let Some(reader) = &state.reader else { break };
            let handle = entry.leaving.as_deref().and_then(|row| row.parse::<PimdirActionHandle>().ok());
            let status = handle.map(|handle| reader.action_status(handle)).transpose().map_err(told)?;
            match status {
                Some(PimdirActionStatus::Applied { .. }) => {
                    exchange.sent += 1;
                    self.mark(&entry, requests::State::Envoye);
                    state.drafts.remove(&entry.id())?;
                }
                Some(PimdirActionStatus::Pending { .. }) => exchange.waiting += 1,
                Some(PimdirActionStatus::Parked { error, .. }) => {
                    self.home.log("envoi", &error);
                    exchange.refused.push(entry.subject.clone());
                    self.mark(&entry, requests::State::Echec);
                    state.drafts.set_leaving(&entry.id(), None)?;
                }
                // It may have left. Sending it again is for the person to say.
                other => {
                    self.home.log("envoi", &format!("{other:?}"));
                    exchange.refused.push(entry.subject.clone());
                    self.mark(&entry, requests::State::Echec);
                    state.drafts.set_leaving(&entry.id(), None)?;
                }
            }
        }
        Ok(exchange)
    }

    /// Keeps with a draft what makes it follow the mail it answers, unless it
    /// is there: that mail may move, or leave this computer, before it does.
    fn follow(&self, draft: &str, answers: &MailId) -> Result<(), Error> {
        // Every few seconds as it is written: the folders are not read for it.
        if self.own()?.drafts.get(draft)?.thread.is_some() {
            return Ok(());
        }
        let mut state = self.state()?;
        // Without it, the answer leaves all the same, alone.
        let Ok(source) = self.body(&state, &answers.local) else { return Ok(()) };
        state.drafts.set_thread(draft, thread_fields(&source))
    }

    fn body(&self, state: &State, id: &str) -> Result<Vec<u8>, Error> {
        let (_, mail) = state.find(id)?;
        let reader = state.reader.as_ref().ok_or(Error::Missing)?;
        let body = match &mail.object {
            Some(object) => reader.blobs().get(object)?,
            None => None,
        };
        body.ok_or_else(|| Error::Refused("Ce mail n'est pas encore entièrement reçu.".into()))
    }
}

/// The fields a mail begins with, one on each line.
fn headers(source: &[u8]) -> String {
    let headers = String::from_utf8_lossy(&source[..source.len().min(64 * 1024)]).replace("\r\n", "\n");
    headers.split("\n\n").next().unwrap_or_default().replace("\n ", " ").replace("\n\t", " ")
}

/// The first field of this name.
fn field<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let mut fields = headers.lines().filter_map(|line| line.split_once(':'));
    fields.find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
}

/// Where the mail asks its answers to go, when that is not to `sender` alone.
/// Whoever wrote it chose these: a single one that is not a plain address, or
/// more of them than can be shown, and the answer goes to the sender.
fn reply_to(source: &[u8], sender: &str) -> Vec<String> {
    /// How many, and how long the field.
    const MOST: (usize, usize) = (10, 4_000);
    let headers = headers(source);
    let Some(asked) = field(&headers, "Reply-To").filter(|asked| asked.len() <= MOST.1) else { return Vec::new() };
    let mut known = HashSet::new();
    let mut all: Vec<String> = mail::addresses(asked).into_iter().map(|one| one.address).collect();
    all.retain(|address| known.insert(address.to_lowercase()));
    let is_plain = all.len() <= MOST.0 && all.iter().all(|address| is_address(address));
    let is_elsewhere = all.iter().any(|address| !address.eq_ignore_ascii_case(sender));
    if is_plain && is_elsewhere { all } else { Vec::new() }
}

/// What makes the answer to `source` follow it in a conversation.
fn thread_fields(source: &[u8]) -> String {
    let headers = headers(source);
    let field = |name: &str| field(&headers, name);
    // Whoever wrote the mail chose them: only plain ones go in the answer.
    let plain = |id: &String| id.len() <= 900 && id.chars().all(|c| c.is_ascii_graphic() && !"<>".contains(c));
    let Some(id) = field("Message-ID").and_then(mail::message_id).filter(plain) else { return String::new() };
    let mut thread = mail::message_ids(field("References").or_else(|| field("In-Reply-To")).unwrap_or_default());
    thread.retain(|known| *known != id && plain(known));
    // The first of the conversation, then its latest.
    if thread.len() > 20 {
        thread.drain(1..thread.len() - 19);
    }
    thread.push(id.clone());
    let references: Vec<String> = thread.iter().map(|id| format!("<{id}>")).collect();
    format!("In-Reply-To: <{id}>\nReferences: {}\n", references.join("\n "))
}

/// The addresses of a field.
fn addresses(line: &str) -> Result<Vec<String>, Error> {
    let refusal = |one: &str| Error::Refused(format!("Cette adresse n'est pas complète : {one}"));
    people(line).map(|one| address_of(one).ok_or_else(|| refusal(one))).collect()
}

/// Whether the files of a mail are still there, and may leave together.
fn check_files(files: &[Joined]) -> Result<(), Error> {
    if let Some(gone) = files.iter().find(|file| !file.path.is_file()) {
        let about = format!("La pièce jointe « {} » n'est plus là. Retire-la, puis joins-la de nouveau.", gone.name);
        return Err(Error::Refused(about));
    }
    match files.iter().map(|file| file.bytes).sum::<u64>() > MOST_JOINED {
        true => Err(Error::Refused("Les pièces jointes dépassent 25 Mo : le mail serait refusé.".into())),
        false => Ok(()),
    }
}

/// All those a mail goes to, each one once.
fn all_recipients(draft: &Draft) -> Result<Vec<String>, Error> {
    recipients(&[&*draft.to, &draft.cc, &draft.bcc].join(","))
}

/// The addresses of a « À » field.
pub(crate) fn recipients(to: &str) -> Result<Vec<String>, Error> {
    let mut known = HashSet::new();
    let mut all = addresses(to)?;
    all.retain(|address| known.insert(address.clone()));
    match all.is_empty() {
        true => Err(Error::Refused("Il manque le destinataire.".into())),
        false => Ok(all),
    }
}

impl Mailbox for Store {
    fn number(&self) -> u32 {
        self.home.number
    }

    fn owner(&self) -> Person {
        let address = self.account().address.clone();
        Person { name: address.clone(), address }
    }

    fn service(&self) -> Option<Service> {
        self.account().service()
    }

    fn folders(&self, blocked: &Blocked) -> Result<Vec<Folder>, Error> {
        let state = self.state()?;
        let mut folders: Vec<Folder> = state
            .folders
            .iter()
            .map(|Mails { role, mails, .. }| Folder {
                role: *role,
                total: mails.len(),
                unread: mails.iter().filter(|mail| !mail.summary.seen && !mail.summary.is_blocked(blocked)).count(),
            })
            .collect();
        let drafts = state.drafts.listed(&self.owner()).len();
        match folders.iter_mut().find(|folder| folder.role == Role::Drafts) {
            Some(folder) => folder.total += drafts,
            None => folders.push(Folder { role: Role::Drafts, total: drafts, unread: 0 }),
        }
        Ok(folders)
    }

    fn find(&self, query: &Query) -> Result<Vec<(Found, Arc<Summary>)>, Error> {
        let none = Search::default();
        let search = query.search.as_ref().unwrap_or(&none);
        // Typing goes on: two letters begin a word of nearly every mail.
        let is_told = search.anywhere.iter().any(|word| word.chars().count() >= 3);
        let words = if is_told { &*search.anywhere } else { &[] };
        let held = Held::look(&self.home.store(), words, &search.files).unwrap_or_else(|error| {
            self.home.log("recherche", &error.to_string());
            Held::default()
        });
        let own = self.account().address.to_lowercase();
        let state = self.state()?;
        // The index of another copy of the store names other mails.
        let is_of = |stamp: &Stamp| held.is_of(&stamp.changes);
        let held = if state.stamp.as_ref().is_some_and(is_of) { held } else { Held::default() };
        let is_there = |summary: &Summary| {
            summary.is_in(query.place, &query.blocked)
                && (!query.unread_only || !summary.seen || query.keep.as_ref() == Some(&summary.id))
        };
        let find = |mail: &Mail| {
            let Mail { seq, summary, searched, .. } = mail;
            let is_written = matches!(summary.folder, Role::Sent | Role::Drafts);
            let in_text = held.texts.iter().map(|mails| mails.contains(seq)).collect::<Vec<_>>();
            let found = search.find(Looked {
                lines: searched,
                own: &own,
                is_written,
                attached: summary.attached,
                in_text: &in_text,
                in_files: !held.files.is_empty() && held.files.iter().all(|mails| mails.contains(seq)),
            })?;
            Some((found, summary.clone()))
        };
        // A mail to oneself is in two folders, and one with a label too. The
        // inbox comes first, the label last.
        let mut once = HashSet::new();
        let mut order: Vec<&Mails> = state.folders.iter().collect();
        order.sort_by_key(|folder| match folder.role {
            Role::Inbox => 0,
            Role::Own(_) => 2,
            _ => 1,
        });
        let mails = order.iter().flat_map(|folder| &folder.mails).filter(|mail| is_there(&mail.summary));
        let mut list: Vec<_> = mails
            .filter_map(|mail| Some((mail.seq, find(mail)?)))
            .filter(|(seq, _)| once.insert(*seq))
            .map(|(_, found)| found)
            .collect();
        let of_draft = |draft: Arc<Summary>| {
            let entry = state.drafts.get(&draft.id.local).ok()?;
            let to = [&*entry.to, &entry.cc, &entry.bcc];
            let searched = searched(&draft.from.address, to.into_iter(), &entry.subject);
            let text = fold(&entry.body);
            let in_text: Vec<bool> = search.anywhere.iter().map(|word| text.contains(word)).collect();
            let looked =
                Looked { lines: &searched, own: &own, is_written: true, in_text: &in_text, ..Looked::default() };
            Some((search.find(looked)?, draft))
        };
        let drafts = state.drafts.listed(&self.owner()).into_iter().filter(|draft| is_there(draft));
        list.extend(drafts.filter_map(of_draft));
        Ok(list)
    }

    fn of_threads(&self, wanted: &HashSet<u64>, first: Role) -> Result<Vec<Arc<Summary>>, Error> {
        let state = self.state()?;
        let is_shown = |role: Role| !matches!(role, Role::Drafts | Role::Trash | Role::Spam);
        let mut order: Vec<&Mails> = state.folders.iter().filter(|folder| is_shown(folder.role)).collect();
        order.sort_by_key(|folder| match folder.role {
            role if role == first => 0,
            Role::Inbox => 1,
            Role::Own(_) => 3,
            _ => 2,
        });
        let mut once = HashSet::new();
        let mails = order.iter().flat_map(|folder| &folder.mails).filter(|mail| wanted.contains(&mail.summary.thread));
        Ok(mails.filter(|mail| once.insert(mail.seq)).map(|mail| mail.summary.clone()).collect())
    }

    fn thread(&self, id: &str) -> Result<Option<u64>, Error> {
        if is_draft(id) {
            return Ok(None);
        }
        let mail = self.state()?.find(id)?.1.summary.clone();
        Ok((mail.folder != Role::Drafts).then_some(mail.thread))
    }

    fn written_to(&self) -> Result<Vec<Person>, Error> {
        let state = self.state()?;
        let sent = state.folders.iter().filter(|folder| folder.role == Role::Sent);
        Ok(sent.flat_map(|folder| &folder.mails).flat_map(|mail| mail.to.clone()).collect())
    }

    fn read(&self, id: &str) -> Result<Message, Error> {
        let state = self.state()?;
        if is_draft(id) {
            let entry = state.drafts.get(id)?.clone();
            let bold = Bold::of(entry.bold, &entry.body);
            return Ok(Message {
                id: self.id(id),
                folder: Role::Drafts,
                from: self.owner(),
                to: entry.to,
                cc: entry.cc,
                bcc: entry.bcc,
                subject: entry.subject,
                date: entry.date,
                body: entry.body,
                page: None,
                attachments: entry
                    .files
                    .iter()
                    .map(|File { name, bytes, .. }| Attachment { name: name.clone(), bytes: *bytes })
                    .collect(),
                files: entry.files.into_iter().map(|File { name, bytes, path }| Joined { name, bytes, path }).collect(),
                reply_to: Vec::new(),
                went_to: Vec::new(),
                copied_to: Vec::new(),
                answers: entry.answers.map(|local| self.id(&local)),
                instead_of: entry.instead_of,
                bold,
            });
        }
        let body = self.body(&state, id)?;
        let mail = state.find(id)?.1;
        let Summary { id, folder, from, mut to, subject, date, .. } = (*mail.summary).clone();
        if folder == Role::Drafts {
            // It can be sent from here: to these, not to what they call themselves.
            to = mail.to.iter().map(|one| &*one.address).collect::<Vec<_>>().join(", ");
        }
        let ([cc, bcc], [went_to, copied_to]) = state.copies(&id.local)?;
        // The rest is work on this mail alone.
        drop(state);
        let Parts { page, attachments } = Parts::of(&body);
        let (reply_to, body) = (reply_to(&body, &from.address), body_text(&body));
        Ok(Message {
            id,
            folder,
            from,
            to,
            cc,
            bcc,
            subject,
            date,
            body,
            page,
            attachments,
            files: Vec::new(),
            reply_to,
            went_to,
            copied_to,
            answers: None,
            instead_of: None,
            bold: Bold::default(),
        })
    }

    fn passage(&self, id: &str, words: &[String]) -> Result<Option<String>, Error> {
        let body = {
            let state = self.state()?;
            if is_draft(id) {
                return Ok(passage(&state.drafts.get(id)?.body, words));
            }
            self.body(&state, id)?
        };
        Ok(passage(&body_text(&body), words))
    }

    fn attachment(&self, id: &str, at: usize) -> Result<Vec<u8>, Error> {
        let body = {
            let state = self.state()?;
            if is_draft(id) {
                let file = state.drafts.get(id)?.files.get(at).ok_or(Error::Missing)?;
                return Ok(fs::read(&file.path)?);
            }
            self.body(&state, id)?
        };
        parts::attachment(&body, at).ok_or(Error::Missing)
    }

    fn change(&self, id: &str, change: Change) -> Result<Before, Error> {
        self.change_all(&[id.to_owned()], change).pop().unwrap_or(Err(Error::Missing))
    }

    fn change_all(&self, ids: &[String], change: Change) -> Vec<Result<Before, Error>> {
        let mut state = match self.state_for_all(ids.iter().map(String::as_str)) {
            Ok(state) => state,
            Err(error) => return ids.iter().map(|_| Err(error.clone())).collect(),
        };
        state.moves.hold();
        let mut outcomes = Vec::new();
        let mut waiting = Vec::new();
        for id in ids {
            let mut actions = Vec::new();
            outcomes.push(self.change_one(&mut state, id, change, &mut actions));
            waiting.extend(actions.into_iter().map(|action| (outcomes.len() - 1, action)));
        }
        if let Err(error) = state.moves.save() {
            return ids.iter().map(|_| Err(error.clone())).collect();
        }
        let actions = waiting.iter().map(|(_, action)| action.clone()).collect();
        // One that the store refuses must not hold the others.
        let handles: Vec<_> = match self.enqueue_all(actions) {
            Ok(handles) => handles.into_iter().map(Ok).collect(),
            Err(error) if waiting.len() == 1 => vec![Err(error)],
            Err(_) => waiting.iter().map(|(_, (collection, action))| self.enqueue(collection, action)).collect(),
        };
        for ((at, (_, action)), handle) in waiting.into_iter().zip(handles) {
            match handle {
                Ok(handle) if matches!(action, PimdirAction::Move { .. }) => {
                    if let Ok(before) = &outcomes[at] {
                        state.queued.insert(before.now.local.clone(), handle);
                    }
                }
                Ok(_) => {}
                Err(error) => outcomes[at] = Err(error),
            }
        }
        outcomes
    }

    fn undo(&self, before: Before) -> Result<(), Error> {
        self.undo_all(vec![before])
    }

    fn undo_all(&self, all: Vec<Before>) -> Result<(), Error> {
        // What Gmail was asked is taken back once it answers: nobody waits.
        let mut state = self.state()?;
        // The others are taken back all the same.
        let mut problem = None;
        let is_gmail = self.account().is_gmail();
        let mut actions = Vec::new();
        let mut owner = None;
        state.moves.hold();
        for before in &all {
            if is_draft(&before.id.local) {
                let back = state.drafts.change(&before.id.local, Some(before.starred), Some(false));
                problem = problem.or(back.err());
                continue;
            }
            let (Ok((seq, now)), Ok((_, then))) = (split(&before.now.local), split(&before.id.local)) else {
                problem = problem.or(Some(Error::Missing));
                continue;
            };
            if now == then {
                continue;
            }
            // Back first: the store takes no change of a mail on its way.
            if is_gmail {
                problem = problem.or(self.relocate(&mut state, &before.now.local, then).err());
                continue;
            }
            let withdrawn = match state.queued.remove(&before.now.local) {
                Some(action) => self.drop_action(&state, &mut owner, action),
                None => Ok(false),
            };
            match withdrawn {
                Ok(true) => {}
                Ok(false) => actions.push((now.to_owned(), PimdirAction::Move { seq, to: then.into() })),
                Err(error) => problem = problem.or(Some(error)),
            }
        }
        drop(owner);
        state.moves.save()?;
        self.enqueue_all(actions)?;
        state.update(&self.home, &self.previews)?;
        let flags = all.iter().filter(|before| !is_draft(&before.id.local)).filter_map(|before| {
            // Not there yet when an exchange held the store: it comes back
            // with the flags it left with.
            let (folder, mail) = state.find(&before.id.local).ok()?;
            // Nothing changed about one that Gmail is moving.
            if state.moves.to(mail.seq, &folder.collection).is_some_and(|one| one.asked) {
                return None;
            }
            Self::flagged(&folder.collection, mail, &[(SEEN, before.seen), (STARRED, before.starred)])
        });
        self.enqueue_all(flags.collect())?;
        problem.map_or(Ok(()), Err)
    }

    fn save_draft(&self, id: Option<&str>, draft: Draft) -> Result<String, Error> {
        let answers = draft.answers.clone();
        let id = self.own()?.drafts.save(id, draft, Timestamp::now().as_second())?;
        if let Some(answers) = answers {
            // Saved all the same.
            let _ = self.follow(&id, &answers);
        }
        Ok(id)
    }

    fn drop_draft(&self, id: &str) -> Result<(), Error> {
        let mut state = self.own()?;
        // Once sent, it is what is left to tell what became of it.
        if state.drafts.get(id).is_ok_and(|entry| entry.leaving.is_some()) {
            return Err(Error::Missing);
        }
        state.drafts.remove(id)
    }

    fn check(&self, draft: &Draft) -> Result<(), Error> {
        all_recipients(draft)?;
        check_files(&draft.files)
    }

    fn send(&self, id: Option<&str>, draft: Draft) -> Result<(), Error> {
        let recipients = all_recipients(&draft)?;
        check_files(&draft.files)?;
        // A draft first: nothing that follows can lose it.
        let saved = self.save_draft(id, draft.clone())?;
        let outcome = self.enqueue_mail(&saved, draft, recipients);
        let mut state = self.own()?;
        match outcome {
            Ok(row) => {
                let Err(error) = state.drafts.set_leaving(&saved, Some(row.to_string())) else { return Ok(()) };
                // Not to be sent again if it leaves all the same.
                if self.withdraw(&state, &row)? {
                    return Err(error);
                }
                self.home.log("envoi", &error.to_string());
                Ok(())
            }
            Err(error) => {
                // Still in the hands of the window, which has no draft of it.
                if id != Some(&saved) {
                    state.drafts.remove(&saved)?;
                }
                Err(error)
            }
        }
    }

    fn requests(&self) -> Vec<Request> {
        self.asked().map_or_else(|_| Vec::new(), |requests| requests.waiting())
    }

    fn answer(&self, request: &Request, send: bool) -> Result<(), Error> {
        use requests::State::{Accepte, Attente, Refuse};
        let id = &*request.id.local;
        if !send {
            return self.asked()?.mark(id, Attente, Refuse);
        }
        // What the person saw, whatever the file says since. Among the drafts
        // first: nothing that follows can lose it.
        let now = Timestamp::now().as_second();
        let saved = self.own()?.drafts.save_accepted(id, request.draft.clone(), now)?;
        let accepted = self.asked()?.mark(id, Attente, Accepte);
        let sent = accepted.and_then(|()| {
            let sent = self.send(Some(&saved), request.draft.clone());
            if sent.is_err() {
                self.asked()?.mark(id, Accepte, Attente)?;
            }
            sent
        });
        if sent.is_err() {
            self.own()?.drafts.remove(&saved)?;
        }
        sent
    }

    fn is_wanted(&self) -> bool {
        self.wanted.swap(false, Ordering::Relaxed)
    }

    fn is_listening(&self) -> bool {
        lock(&self.ear).as_ref().is_some_and(Ear::is_open)
    }

    fn exchange(&self, whole: bool) -> Result<Exchange, Error> {
        let began = Utc::now();
        let outcome = self.exchange_since(began, whole);
        if let Err(error) = &outcome
            && whole
        {
            agents::mark_failed(&self.home, began, &error.to_string());
        }
        outcome
    }
}

impl Store {
    fn exchange_since(&self, began: DateTime<Utc>, whole: bool) -> Result<Exchange, Error> {
        if self.renewing.load(Ordering::Relaxed) {
            return Err(Error::Offline);
        }
        let mut doubts = lock(&self.exchange);
        self.hold_others()?;
        if whole {
            self.learn_labels()?;
            // Before the reception, which then has no old mail to go back to.
            self.tell_flags()?;
        }
        let refused_moves = if whole { self.move_there()? } else { 0 };
        if self.recent.swap(self.period().recent(), Ordering::Relaxed) != self.period().recent() {
            self.account().write_configs(&self.home)?;
        }
        let (period, mut reached, start) = (self.period(), Reached::of(&self.home), Instant::now());
        let asked = match self.account().is_dated() {
            true => reached.next(period, Timestamp::now()),
            false => (Look::Recent, u32::MAX),
        };
        let before = lock(&self.watched).take();
        let watch = match whole && asked.0 == Look::Recent && doubts.is_empty() {
            true => self.watch(asked.1)?,
            false => None,
        };
        // The marks of the last exchange stay, with their age.
        let unchanged = before.filter(|before| watch.as_ref().is_some_and(|now| now.is_as(before)));
        let mut answer = match whole {
            true if unchanged.is_some() => Answer::nothing_new(),
            true => self.receive(&mut doubts, asked, &mut reached)?,
            false => self.sync(&["--intents-only"])?,
        };
        // The last mail of a label was deleted here: no need to doubt for long.
        if whole && !doubts.is_empty() && self.state()?.moves.all().iter().any(|one| one.asked) {
            answer = self.receive(&mut doubts, asked, &mut reached)?;
        }
        let blocked = self.account().is_send_blocked(&answer.sending_errors());
        if blocked {
            self.keep_here()?;
        }
        let mut exchange = self.settle()?;
        exchange.blocked = blocked || self.account().blocked;
        // What did not leave is told by itself, and all the rest went well.
        let whole_but_sent = blocked && answer.only_sending_failed();
        let held = if whole_but_sent { Vec::new() } else { answer.held() };
        self.home.log("reste", &held.join("\n"));
        exchange.held = held.len() + refused_moves;
        if whole && matches!(answer.code, 0 | 3) {
            agents::mark_received(&self.home, began);
            reached.done(asked.0, asked.1, start.elapsed(), answer.downloaded(), Timestamp::now());
            reached.keep(&self.home)?;
            let mut state = self.state()?;
            state.untold.clear();
            // Doubted, a folder just emptied still has its mails here.
            let left = state.settle_moves(doubts.is_empty())?;
            drop(state);
            // A folder just emptied is believed at the next exchange.
            if doubts.is_empty() {
                exchange.held += left;
            }
        }
        if !matches!(answer.code, 0 | 3) && !whole_but_sent {
            let reason = answer.reason();
            self.home.log("echange", &reason);
            if whole {
                reached.failed(asked.0);
                reached.keep(&self.home)?;
            }
            return match self.account().failure(&self.home, &reason) {
                Error::SignIn => {
                    // It would be refused as well, again and again.
                    self.stop_listening();
                    Err(Error::SignIn)
                }
                // What was sent or refused is worth more than the failure.
                _ if answer.code == INCOMPLETE && (exchange.sent > 0 || !exchange.refused.is_empty()) => Ok(exchange),
                _ if answer.code == INCOMPLETE => Err(Error::Offline),
                _ => Err(Error::Storage("La réception a échoué.".into())),
            };
        }
        if whole {
            let (blobs, hashes) = {
                let state = self.state()?;
                let Some(reader) = &state.reader else { return Ok(exchange) };
                let mails = state.folders.iter().flat_map(|folder| &folder.mails);
                (reader.blobs(), mails.filter_map(|mail| mail.object.clone()).collect())
            };
            self.previews.complete(&blobs, hashes)?;
            self.drop_old(period, &mut reached)?;
            self.keep_lists()?;
            // The person may have chosen another one meanwhile.
            let (period, now) = (self.period(), Timestamp::now());
            exchange.goes_on = matches!(answer.code, 0 | 3) && reached.may_go_on(period, now);
            exchange.since = reached.since(now).filter(|_| reached.is_behind(period)).map(Timestamp::as_second);
            if answer.code == 0 && doubts.is_empty() && exchange.held == 0 {
                *lock(&self.watched) = unchanged.or(watch);
            }
            self.keep_listening();
        }
        Ok(exchange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tools;
    use io_pimdir::{
        change::{PimdirDropReason, PimdirWriteOp},
        client::PimdirSourceStore,
        collection::PimdirCheckpoint,
        placement::{PimdirBase, PimdirHandle, PimdirLevel, PimdirPlacement, PimdirStatus},
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn a_folder_read_by_pages_has_all_its_mails_in_order() {
        let none = PathBuf::new;
        let tools = Tools {
            neverest: none(),
            himalaya: none(),
            ortie: none(),
            carillon: none(),
            microsoft: none(),
            vault: Vec::new(),
        };
        let data = std::env::temp_dir().join(format!("mail-pages-{}", std::process::id()));
        let home = Home { data, tools, number: 1 };
        fs::create_dir_all(&home.data).unwrap();
        let mut store = PimdirStore::open(home.store()).unwrap().for_account(NAME).for_source("a").unwrap();
        let folders = [
            ("Famille/Archive", None, 1),
            ("Tous les messages", Some("all"), 1),
            ("Outbox", None, 0),
            ("Notes", None, PAGE),
            ("Archive", None, 0),
            ("INBOX", Some("inbox"), 2 * PAGE + 10),
        ];
        for (name, role, count) in folders {
            store.ensure_collection(name, KIND).unwrap();
            store.set_collection_name(name, name).unwrap();
            store.set_collection_role(name, role).unwrap();
            let put = |number: usize| {
                let summary = mail::PimdirMailSummary {
                    subject: format!("Mail {number}"),
                    // Many at the same time, on both sides of a page.
                    date: Some(format!("2026-01-{:02}T10:00:00Z", 1 + number / 100)),
                    ..Default::default()
                };
                PimdirWriteOp::UpsertPlacement(PimdirPlacement {
                    sort_key: Default::default(),
                    collection: name.into(),
                    handle: PimdirHandle(number.to_string()),
                    link_id: Some(PimdirLinkId(format!("mid:{name}:{number}"))),
                    object: None,
                    level: PimdirLevel::Meta,
                    summary: Some(PimdirSummary::Mail(summary)),
                    flags: PimdirFlags::from_iter([SEEN, STARRED].into_iter().take(number % 7 % 3)),
                    status: PimdirStatus::Clean,
                    conflict_revision: None,
                    conflict_object: None,
                    base: None,
                    origin: None,
                    server_object_id: None,
                })
            };
            store.write((0..count).map(put).collect()).unwrap();
        }
        let previews = Previews::open(home.data.join(previews::FILE));
        let reader = PimdirReader::open(home.store()).unwrap().with_pending();
        let read = read_all(&reader, &home, &previews).unwrap();

        let shown: Vec<_> = read.iter().map(|folder| (&*folder.collection, folder.role, folder.mails.len())).collect();
        let expected = [
            ("INBOX", Role::Inbox, 2 * PAGE + 10),
            ("Notes", Role::own("Notes"), PAGE),
            ("Archive", Role::Archive, 0),
            ("Famille/Archive", Role::own("Famille/Archive"), 1),
        ];
        assert_eq!(shown.len(), expected.len());
        assert!(expected.iter().all(|one| shown.contains(one)), "{shown:?}");
        assert_eq!((shown[0].0, shown[3].0), ("INBOX", "Famille/Archive"));
        let told = |mail: &Mail| format!("{} {:?} {:?} {:?}", mail.seq, mail.link, mail.summary, mail.flags);
        for folder in &read {
            let whole = reader.list_summaries(&folder.collection, None, 10 * PAGE).unwrap();
            let whole = whole.into_iter().map(|item| Mail::new(item, 1, folder.role, &folder.collection, &previews));
            assert!(folder.mails.iter().map(told).eq(whole.map(|mail| told(&mail))), "{}", folder.collection);
        }
        // The room taken by what the store told is given back.
        assert!(read[0].mails.capacity() <= 2 * read[0].mails.len());
        let _ = fs::remove_dir_all(&home.data);
    }

    #[test]
    fn the_people_to_write_to_are_read_or_refused() {
        assert_eq!(
            recipients("Léa <Lea@Studio.example>; b@c.example,").unwrap(),
            ["lea@studio.example", "b@c.example"]
        );
        assert!(matches!(recipients(" , "), Err(Error::Refused(_))));
        assert!(matches!(recipients("a@b.example, lea"), Err(Error::Refused(_))));
        let draft = |to: &str, bcc: &str| Draft {
            to: to.into(),
            cc: "b@c.example".into(),
            bcc: bcc.into(),
            ..Draft::default()
        };
        assert_eq!(
            all_recipients(&draft("a@c.example", "B@c.example; d@c.example")).unwrap(),
            ["a@c.example", "b@c.example", "d@c.example"]
        );
        assert_eq!(all_recipients(&draft("", "")).unwrap(), ["b@c.example"]);
        assert!(all_recipients(&draft("a@c.example", "zoé")).is_err());
    }

    #[test]
    fn an_answer_goes_where_the_mail_asks() {
        let asked = |field: &str| reply_to(format!("From: a@b.example\r\n{field}\r\n\r\nx").as_bytes(), "A@b.example");
        assert_eq!(asked("Reply-To: \"Martin, Zoé\" <zoe@c.example>"), ["zoe@c.example"]);
        assert_eq!(asked("reply-to: a@b.example,\r\n <l@c.example>, L@c.example"), ["a@b.example", "l@c.example"]);
        // Nothing asked, the sender, no address, one that hides another, too many.
        let hidden = format!("Reply-To: <zoe@c.example{}l@c.example>", " ".repeat(300));
        let many = format!("Reply-To: {}", (0..11).map(|at| format!("p{at}@c.example,")).collect::<String>());
        let long = format!("Reply-To: {}", "zoe@c.example,".repeat(400));
        let refused =
            ["X: y", "Reply-To: A@B.example", "Reply-To:", "Reply-To: zoe, l@c.example", &hidden, &many, &long];
        for field in refused {
            assert!(asked(field).is_empty(), "{field}");
        }
        // What the text says is not asked by the mail.
        assert!(reply_to(b"Subject: x\r\n\r\nReply-To: zoe@c.example", "a@b.example").is_empty());
    }

    #[test]
    fn an_answer_follows_its_conversation() {
        let source = b"Message-ID: <c@x>\r\nReferences: <a@x>\r\n <b@x>\r\nSubject: x\r\n\r\nMessage-ID: <no@x>";
        assert_eq!(thread_fields(source), "In-Reply-To: <c@x>\nReferences: <a@x>\n <b@x>\n <c@x>\n");
        assert_eq!(thread_fields(b"Subject: x\r\n\r\nrien"), "");
    }

    #[test]
    fn only_plain_ids_go_in_an_answer() {
        assert_eq!(thread_fields(b"Message-ID: <a\rX: b@x>\r\n\r\n"), "");
        let source = b"Message-ID: <c@x>\r\nReferences: <a\rX: b@x> <b@x>\r\n\r\n";
        let fields = thread_fields(source);
        assert!(!fields.contains('\r') && fields.starts_with("In-Reply-To: <c@x>\n"), "{fields}");
    }

    /// Mails in a store of their own, as Neverest writes them.
    struct Trial {
        home: Home,
        store: PimdirSourceStore,
        previews: Previews,
        state: State,
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.home.data);
        }
    }

    impl Trial {
        fn new(name: &str) -> Self {
            let data = std::env::temp_dir().join(format!("mail-relecture-{name}-{}", std::process::id()));
            let none = PathBuf::new;
            let tools = Tools {
                neverest: none(),
                himalaya: none(),
                ortie: none(),
                carillon: none(),
                microsoft: none(),
                vault: Vec::new(),
            };
            let home = Home { data: data.clone(), tools, number: 1 };
            fs::create_dir_all(&data).unwrap();
            let store = PimdirStore::open(home.store()).unwrap().for_account(NAME).for_source("a").unwrap();
            let state = Self::start(&data);
            Self { home, store, previews: Previews::open(data.join(previews::FILE)), state }
        }

        /// The state as the app starts.
        fn start(data: &Path) -> State {
            State {
                reader: None,
                stamp: None,
                folders: Vec::new(),
                unkept: 0,
                drafts: Drafts::open(data.join(drafts::FILE), 1).unwrap(),
                queued: HashMap::new(),
                moves: Moves::open(data.join(moves::FILE)).unwrap(),
                untold: HashSet::new(),
            }
        }

        /// Starts again. Whether what was kept of the lists served.
        fn start_again(&mut self) -> bool {
            self.state = Self::start(&self.home.data);
            self.update();
            self.state.unkept != usize::MAX
        }

        fn folder(&mut self, name: &str, role: Option<&str>) {
            self.store.ensure_collection(name, KIND).unwrap();
            self.store.set_collection_name(name, name).unwrap();
            self.store.set_collection_role(name, role).unwrap();
            let (collection, checkpoint) = (name.into(), PimdirCheckpoint(b"1".to_vec()));
            self.store.write(vec![PimdirWriteOp::SetCheckpoint { collection, checkpoint }]).unwrap();
        }

        fn put(&mut self, folder: &str, number: u32, flags: &[&str]) {
            let summary = mail::PimdirMailSummary {
                subject: format!("Mail {number}"),
                date: Some(format!("2026-01-{number:02}T10:00:00Z")),
                ..Default::default()
            };
            self.put_with(folder, number, flags, summary);
        }

        fn put_with(&mut self, folder: &str, number: u32, flags: &[&str], summary: mail::PimdirMailSummary) {
            let flags = PimdirFlags::from_iter(flags.iter().copied());
            let placement = PimdirPlacement {
                sort_key: Default::default(),
                collection: folder.into(),
                handle: PimdirHandle(number.to_string()),
                link_id: Some(PimdirLinkId(format!("mid:{number}"))),
                object: None,
                level: PimdirLevel::Meta,
                summary: Some(PimdirSummary::Mail(summary)),
                flags: flags.clone(),
                status: PimdirStatus::Clean,
                conflict_revision: None,
                conflict_object: None,
                base: Some(PimdirBase { flags, revision: None, object: None }),
                origin: None,
                server_object_id: None,
            };
            self.store.write(vec![PimdirWriteOp::UpsertPlacement(placement)]).unwrap();
        }

        fn drop_mail(&mut self, folder: &str, number: u32) {
            let (collection, handle) = (folder.into(), PimdirHandle(number.to_string()));
            let reason = PimdirDropReason::Deleted;
            self.store.write(vec![PimdirWriteOp::DropPlacement { collection, handle, reason }]).unwrap();
        }

        /// What Neverest does to every folder at each exchange.
        fn mark(&self) {
            for (at, one) in self.store.list_collections().unwrap().iter().enumerate() {
                let color = format!("{}-{at}", self.store.change_cursor().unwrap().changed);
                self.store.set_collection_presentation(&one.id, Some(&color), None, None).unwrap();
            }
        }

        /// Reads the changes, and compares with the store read whole. Whether
        /// the mails that did not change were left alone.
        fn update(&mut self) -> bool {
            fn told(folders: &[Mails]) -> Vec<(Role, String, Vec<String>)> {
                let mails = |folder: &Mails| {
                    let mut mails: Vec<_> =
                        folder.mails.iter().map(|mail| format!("{:?} {:?}", mail.summary, mail.flags)).collect();
                    mails.sort();
                    mails
                };
                folders.iter().map(|folder| (folder.role, folder.collection.clone(), mails(folder))).collect()
            }
            let one = |state: &State| {
                let mut mails = state.folders.iter().flat_map(|folder| &folder.mails);
                mails.find(|mail| mail.summary.subject == "Mail 28").map(|mail| mail.summary.clone())
            };
            let before = one(&self.state);
            self.state.update(&self.home, &self.previews).unwrap();
            let whole = read_all(self.state.reader.as_ref().unwrap(), &self.home, &self.previews).unwrap();
            assert_eq!(told(&self.state.folders), told(&whole));
            before.zip(one(&self.state)).is_some_and(|(before, now)| Arc::ptr_eq(&before, &now))
        }

        fn count(&self, folder: &str) -> Option<usize> {
            self.state.folders.iter().find(|one| one.collection == folder).map(|one| one.mails.len())
        }
    }

    /// « Mail 28 » never changes: read again, the whole store was.
    #[test]
    fn only_what_changed_is_read_again() {
        let mut trial = Trial::new("changes");
        for (name, role) in
            [("INBOX", Some("inbox")), ("Tous", Some("all")), ("Rangés", None), ("Notes", None), ("Vide", None)]
        {
            trial.folder(name, role);
        }
        // The last one of all: the store forgets the oldest.
        for number in (2..=9).chain([28]) {
            trial.put("INBOX", number, &[]);
            trial.put("Tous", number, &[]);
        }
        assert!(!trial.update(), "the first time");
        assert_eq!((trial.count("INBOX"), trial.count("Tous"), trial.count("Notes")), (Some(9), None, None));

        trial.mark();
        assert!(trial.update(), "nothing changed");
        trial.mark();
        trial.put("INBOX", 10, &[]);
        trial.put("Tous", 10, &[]);
        trial.put("INBOX", 2, &[SEEN, STARRED]);
        trial.drop_mail("INBOX", 5);
        trial.put("Vide", 5, &[]);
        assert!(trial.update(), "a mail came, one changed and one moved");
        assert_eq!((trial.count("INBOX"), trial.count("Vide")), (Some(9), Some(1)));

        // The store forgets old mails without a word, and others came since.
        trial.mark();
        let forgotten = trial.store.evict_before("INBOX", "2026-01-05T00:00:00Z").unwrap().seqs.len();
        assert_eq!(forgotten, 3, "mails 2 to 4");
        for number in 11..=13 {
            trial.put("INBOX", number, &[]);
        }
        assert!(trial.update(), "as many came as left");
        assert_eq!(trial.count("INBOX"), Some(9));

        // Outlook's own folders show with a mail, and only then.
        trial.put("Notes", 14, &[]);
        trial.update();
        assert_eq!(trial.count("Notes"), Some(1));
        trial.drop_mail("Notes", 14);
        trial.update();
        assert_eq!(trial.count("Notes"), None);

        // Made, renamed, given another use, removed.
        trial.folder("Voyages", None);
        trial.update();
        assert_eq!(trial.count("Voyages"), Some(0));
        trial.store.set_collection_name("Voyages", "Vacances").unwrap();
        trial.update();
        trial.store.set_collection_role("Voyages", Some("archive")).unwrap();
        trial.update();
        trial.store.rename_collection("Rangés", "Classés").unwrap();
        trial.update();
        assert_eq!((trial.count("Rangés"), trial.count("Classés")), (None, Some(0)));
        assert!(trial.store.delete_collection("Voyages").unwrap());
        trial.update();
        assert_eq!(trial.count("Voyages"), None);

        // Another copy of the store in its place.
        assert!(!{
            trial.store.raise_incarnation(None).unwrap();
            trial.update()
        });
    }

    #[test]
    fn a_start_goes_on_from_the_lists_kept() {
        let mut trial = Trial::new("listes");
        trial.folder("INBOX", Some("inbox"));
        trial.folder("Rangés", None);
        for number in 1..=20 {
            trial.put("INBOX", number, if number % 2 == 0 { &[SEEN] } else { &[] });
        }
        assert!(!trial.start_again(), "nothing was kept yet");
        let text = trial.state.lists_to_keep().expect("all was read");
        kept::keep(&trial.home.data, &text).unwrap();
        assert!(trial.state.lists_to_keep().is_none(), "nothing changed since");
        assert!(trial.start_again(), "nothing changed");

        // Meanwhile an agent, or a reception that was cut.
        trial.mark();
        trial.put("INBOX", 21, &[]);
        trial.put("INBOX", 3, &[SEEN, STARRED]);
        trial.drop_mail("INBOX", 5);
        trial.put("Rangés", 5, &[]);
        trial.store.evict_before("INBOX", "2026-01-03T00:00:00Z").unwrap();
        assert!(trial.start_again(), "some changed");
        assert_eq!((trial.count("INBOX"), trial.count("Rangés")), (Some(18), Some(1)));

        // Damaged, or of another version: the store is read whole.
        let other = String::from_utf8(text.clone()).unwrap().replacen("\"format\":", "\"format\":9", 1);
        for damaged in [&text[..text.len() / 2], b"", &vec![0; text.len()], other.as_bytes()] {
            kept::keep(&trial.home.data, damaged).unwrap();
            assert!(!trial.start_again());
        }
        // A mail is missing in it, and the store has no word of it.
        trial.start_again();
        trial.state.folders[0].mails.remove(0);
        let short = trial.state.lists_to_keep().unwrap();
        kept::keep(&trial.home.data, &short).unwrap();
        assert!(!trial.start_again(), "a mail was missing");
        kept::keep(&trial.home.data, &text).unwrap();
        trial.store.raise_incarnation(None).unwrap();
        assert!(!trial.start_again(), "another copy of the store");
    }

    /// If this fails, what is made of a mail changed: raise `kept::FORMAT` with
    /// it, or the lists kept before would still show the old one.
    #[test]
    fn what_is_kept_of_a_mail_is_known() {
        let mut trial = Trial::new("format");
        trial.folder("Envoyés", Some("sent"));
        let address = |name: &str, address: &str| PimdirAddress { name: Some(name.into()), address: address.into() };
        let summary = mail::PimdirMailSummary {
            subject: "Été\n2026".into(),
            from: vec![address("Zoé", "zoe@boite.example")],
            to: vec![address("Léa  F", "lea@boite.example")],
            cc: vec![address("Max", "max@boite.example")],
            date: Some("2026-01-01T10:00:00Z".into()),
            message_id: Some("a@x".into()),
            in_reply_to: vec!["b@x".into()],
            ..Default::default()
        };
        trial.put_with("Envoyés", 1, &[SEEN], summary);
        trial.update();
        let text = String::from_utf8(trial.state.lists_to_keep().unwrap()).unwrap();
        let mails = &text[text.find("\"mails\":").unwrap()..];
        let expected = concat!(
            r#""mails":[[1,"mid:1",0,null,"Zoé","zoe@boite.example","Léa F","Été 2026",1767261600,false,"#,
            r#"[["Léa F","lea@boite.example"]],"zoe zoe@boite.example\nlea f lea@boite.example, "#,
            r#"max max@boite.example\nete 2026",16621852846708502484,[47622155325163269]]]}]}"#,
        );
        assert_eq!(mails, expected);
        assert!(text.starts_with("{\"format\":2,"));
    }

    #[test]
    fn a_conversation_follows_what_comes_and_goes() {
        let mut trial = Trial::new("conversation");
        for (name, role) in [("INBOX", Some("inbox")), ("Envoyés", Some("sent")), ("Corbeille", Some("trash"))] {
            trial.folder(name, role);
        }
        let put = |trial: &mut Trial, folder: &str, number: u32, answered: Option<u32>| {
            let summary = mail::PimdirMailSummary {
                subject: format!("Mail {number}"),
                message_id: Some(format!("{number}@x")),
                in_reply_to: answered.map(|answered| format!("{answered}@x")).into_iter().collect(),
                ..Default::default()
            };
            trial.put_with(folder, number, &[], summary);
        };
        let thread = |trial: &Trial, number: u32| {
            let mut mails = trial.state.folders.iter().flat_map(|folder| &folder.mails);
            mails.find(|mail| mail.summary.subject == format!("Mail {number}")).unwrap().summary.thread
        };
        put(&mut trial, "INBOX", 1, None);
        put(&mut trial, "INBOX", 3, Some(2));
        put(&mut trial, "INBOX", 28, None);
        trial.update();
        assert!(thread(&trial, 1) != thread(&trial, 3));
        // The one between them comes last.
        put(&mut trial, "Envoyés", 2, Some(1));
        assert!(trial.update(), "the others were left alone");
        assert!(thread(&trial, 1) == thread(&trial, 3) && thread(&trial, 1) == thread(&trial, 2));
        assert!(thread(&trial, 28) != thread(&trial, 1));
        let text = trial.state.lists_to_keep();
        trial.drop_mail("Envoyés", 2);
        put(&mut trial, "Corbeille", 2, Some(1));
        assert!(trial.update());
        assert_eq!(thread(&trial, 1), thread(&trial, 3));
        // The same after a start, from the lists kept.
        kept::keep(&trial.home.data, &text.unwrap_or_else(|| trial.state.lists_to_keep().unwrap())).unwrap();
        assert!(trial.start_again());
        assert_eq!(thread(&trial, 1), thread(&trial, 3));
    }

    #[test]
    fn a_mail_on_its_way_follows_its_changes() {
        let mut trial = Trial::new("deplacement");
        trial.folder("INBOX", Some("inbox"));
        trial.folder("Rangés", None);
        for number in [2, 28] {
            trial.put("INBOX", number, &[]);
        }
        trial.update();
        let mail = |trial: &Trial, folder: usize| {
            let mut mails = trial.state.folders[folder].mails.iter();
            mails.find(|mail| mail.summary.subject == "Mail 2").map(|mail| (mail.seq, mail.summary.seen))
        };
        let (seq, _) = mail(&trial, 0).unwrap();
        let mut queue = PimdirProducer::open(trial.home.store(), PRODUCER).unwrap().for_account(NAME);
        queue.enqueue("INBOX", &PimdirAction::Move { seq, to: "Rangés".into() }, None).unwrap();
        assert!(trial.update());
        assert_eq!((mail(&trial, 0), mail(&trial, 1)), (None, Some((seq, false))));
        // Read elsewhere meanwhile.
        trial.put("INBOX", 2, &[SEEN]);
        assert!(trial.update());
        assert_eq!(mail(&trial, 1), Some((seq, true)));
    }

    /// Taken back after Gmail was asked: it shows at home the whole time, even
    /// while the store has it nowhere.
    #[test]
    fn a_mail_on_its_way_back_never_leaves_the_list() {
        // Windows keeps the folder of the first until its files are closed.
        for (name, is_quick) in [("retour-vite", true), ("retour", false)] {
            let mut trial = Trial::new(name);
            trial.folder("INBOX", Some("inbox"));
            trial.folder("Corbeille", Some("trash"));
            trial.folder("Famille", None);
            for number in [2, 28] {
                trial.put("INBOX", number, &[]);
            }
            trial.put("Famille", 2, &[]);
            let update = |trial: &mut Trial| trial.state.update(&trial.home, &trial.previews).unwrap();
            let there = |trial: &Trial| (trial.count("INBOX"), trial.count("Corbeille"));
            update(&mut trial);
            let (home, away) = ((Some(2), Some(0)), (Some(1), Some(1)));
            let inbox = |trial: &Trial| trial.state.folder(Role::Inbox).unwrap().mails.clone();
            let mail = inbox(&trial).into_iter().find(|mail| mail.summary.subject == "Mail 2").unwrap();
            let before = mail.summary.clone();
            let (seq, uid, to) = (mail.seq, "2".to_owned(), "Corbeille".to_owned());
            trial.state.moves.add(Move { seq, from: "INBOX".into(), to, uid, asked: false, then: None }).unwrap();
            trial.state.moves.ask().unwrap();
            update(&mut trial);
            assert_eq!(there(&trial), away);
            let one = trial.state.moves.all()[0].clone();
            trial.state.moves.redirect(&one, "INBOX").unwrap();
            if !is_quick {
                update(&mut trial);
                assert_eq!(there(&trial), home);
            }
            let is_same = |trial: &Trial| inbox(trial).iter().any(|mail| mail.summary == before);
            // The folder it left is not believed empty yet: nothing is sure.
            assert_eq!(trial.state.settle_moves(false).unwrap(), 0);
            assert_eq!(trial.state.moves.all().len(), 1);
            trial.drop_mail("INBOX", 2);
            for _ in 0..2 {
                update(&mut trial);
                assert!(there(&trial) == home && is_same(&trial));
                trial.mark();
            }
            trial.put("Corbeille", 2, &[]);
            update(&mut trial);
            assert!(there(&trial) == home && is_same(&trial));
            // It is there: Gmail is to be asked the way back.
            assert_eq!(trial.state.settle_moves(true).unwrap(), 0);
            update(&mut trial);
            assert!(there(&trial) == home && is_same(&trial));
            let back = &trial.state.moves.all()[0];
            assert_eq!((&*back.from, &*back.to, back.asked), ("Corbeille", "INBOX", false));
        }
    }
}
