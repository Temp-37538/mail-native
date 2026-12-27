//! Des boîtes fictives, en mémoire : tout y est inventé, et rien ne survit à la
//! fermeture. Assez de mails pour juger la vitesse.
mod mails;

use crate::{
    Attachment, Before, Blocked, Bold, Change, Draft, Error, Exchange, Folder, Found, Joined, MailId, Mailbox, Message,
    Person, Place, Query, Role, Service, Summary,
    accounts::addressees,
    search::{Looked, searched},
    text::{fold, preview},
    threads,
};
use std::collections::HashSet;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};

const HOUR: i64 = 3_600;

struct Mail {
    summary: Arc<Summary>,
    body: String,
    /// Those in copy, then those in hidden copy.
    copies: [String; 2],
    attachments: Vec<Attachment>,
    files: Vec<Joined>,
    /// See [`Draft::instead_of`].
    instead_of: Option<String>,
    /// See [`Draft::answers`].
    answers: Option<MailId>,
    /// See [`Draft::bold`].
    bold: Bold,
    /// See [`searched`].
    searched: String,
    /// Its text, folded.
    text: String,
}

impl Mail {
    fn new(summary: Summary, body: String, attachments: Vec<Attachment>) -> Self {
        let Summary { from, to, subject, .. } = &summary;
        let searched = searched(&format!("{} {}", from.name, from.address), [&**to].into_iter(), subject);
        let text = fold(&body);
        let summary = Arc::new(summary);
        Self {
            summary,
            body,
            copies: Default::default(),
            attachments,
            files: Vec::new(),
            instead_of: None,
            answers: None,
            bold: Bold::default(),
            searched,
            text,
        }
    }
}

struct State {
    /// The latest first.
    mails: Vec<Mail>,
    /// Drafts made since the start.
    made: usize,
}

impl State {
    fn find(&mut self, id: &str) -> Result<&mut Mail, Error> {
        self.mails.iter_mut().find(|mail| mail.summary.id.local == id).ok_or(Error::Missing)
    }
}

/// How many mailboxes there are, numbered from 1.
pub const ACCOUNTS: u32 = 3;

pub struct Demo {
    number: u32,
    state: Mutex<State>,
    /// Whether its server is out of reach.
    cut: AtomicBool,
    clock: fn() -> i64,
}

impl Demo {
    /// The mails are dated back from what `clock` says, in epoch seconds.
    pub fn new(number: u32, clock: fn() -> i64) -> Self {
        let mut mails = mails::all(number, clock());
        mails.sort_by_key(|mail| std::cmp::Reverse(mail.summary.date));
        Self { number, state: Mutex::new(State { mails, made: 0 }), cut: AtomicBool::new(false), clock }
    }

    /// A mailbox with nothing in it yet.
    pub fn empty(number: u32, clock: fn() -> i64) -> Self {
        Self { number, state: Mutex::new(State { mails: Vec::new(), made: 0 }), cut: AtomicBool::new(false), clock }
    }

    pub fn cut(&self, cut: bool) {
        self.cut.store(cut, Ordering::Relaxed);
    }

    /// Has an answer to the mail `answered` come to the inbox. Answers its id.
    pub fn answer(&self, answered: &str, address: &str, date: i64) -> String {
        let Summary { subject, thread, .. } = (*self.state().find(answered).expect("a mail").summary).clone();
        let id = self.arrive(&subject, address, date);
        Arc::make_mut(&mut self.state().find(&id).expect("just put").summary).thread = thread;
        id
    }

    /// Has a mail come to the inbox. Answers its id.
    pub fn arrive(&self, subject: &str, address: &str, date: i64) -> String {
        let mut state = self.state();
        state.made += 1;
        let id = format!("arrive-{}", state.made);
        let summary = Summary {
            id: self.id(&id),
            folder: Role::Inbox,
            from: Person { name: String::new(), address: address.to_owned() },
            to: self.owner().address,
            subject: subject.to_owned(),
            preview: String::new(),
            date,
            seen: false,
            starred: false,
            attached: false,
            thread: threads::key(&id),
        };
        let at = state.mails.partition_point(|mail| mail.summary.date > date);
        state.mails.insert(at, Mail::new(summary, String::new(), Vec::new()));
        id
    }

    fn id(&self, local: &str) -> MailId {
        MailId { account: self.number, local: local.to_owned() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Mailbox for Demo {
    fn number(&self) -> u32 {
        self.number
    }

    fn owner(&self) -> Person {
        mails::owner(self.number)
    }

    /// Two of the same one, as anyone can have.
    fn service(&self) -> Option<Service> {
        Some(if self.number == 2 { Service::Microsoft } else { Service::Google })
    }

    fn folders(&self, blocked: &Blocked) -> Result<Vec<Folder>, Error> {
        let state = self.state();
        let roles = [Role::Inbox, Role::Drafts, Role::Sent, Role::Archive, Role::Spam, Role::Trash];
        let roles = roles.into_iter().chain(mails::own(self.number).iter().map(|(role, _)| *role));
        let mut folders: Vec<Folder> = roles.map(|role| Folder { role, total: 0, unread: 0 }).collect();
        for mail in state.mails.iter().filter(|mail| !mail.summary.is_blocked(blocked)) {
            for folder in folders.iter_mut().filter(|folder| folder.role == mail.summary.folder) {
                folder.total += 1;
                folder.unread += usize::from(!mail.summary.seen);
            }
        }
        Ok(folders)
    }

    fn find(&self, query: &Query) -> Result<Vec<(Found, Arc<Summary>)>, Error> {
        let own = self.owner().address;
        let find = |mail: &Mail| {
            let summary = &mail.summary;
            let is_there = summary.is_in(query.place, &query.blocked)
                && (!query.unread_only || !summary.seen || query.keep.as_ref() == Some(&summary.id));
            let Some(search) = &query.search else { return is_there.then_some(Found::People) };
            let in_text: Vec<bool> = search.anywhere.iter().map(|word| mail.text.contains(word)).collect();
            let names: Vec<String> = mail.attachments.iter().map(|file| fold(&file.name)).collect();
            let in_files = search.files.iter().all(|word| names.iter().any(|name| name.contains(word)));
            let is_written = matches!(summary.folder, Role::Sent | Role::Drafts);
            let find = || {
                search.find(Looked {
                    lines: &mail.searched,
                    own: &own,
                    is_written,
                    attached: summary.attached,
                    in_text: &in_text,
                    in_files,
                })
            };
            is_there.then(find).flatten()
        };
        let state = self.state();
        Ok(state.mails.iter().filter_map(|mail| Some((find(mail)?, mail.summary.clone()))).collect())
    }

    fn of_threads(&self, wanted: &HashSet<u64>, _: Role) -> Result<Vec<Arc<Summary>>, Error> {
        let state = self.state();
        let mails = state.mails.iter().map(|mail| &mail.summary).filter(|mail| wanted.contains(&mail.thread));
        Ok(mails.filter(|mail| !matches!(mail.folder, Role::Drafts | Role::Trash | Role::Spam)).cloned().collect())
    }

    fn thread(&self, id: &str) -> Result<Option<u64>, Error> {
        let mail = self.state().find(id)?.summary.clone();
        Ok((mail.folder != Role::Drafts).then_some(mail.thread))
    }

    fn written_to(&self) -> Result<Vec<Person>, Error> {
        let query = Query {
            place: Place::Folder(Role::Sent),
            search: None,
            unread_only: false,
            keep: None,
            blocked: Arc::default(),
        };
        Ok(self.list(&query)?.iter().flat_map(|mail| addressees(&mail.to)).collect())
    }

    fn read(&self, id: &str) -> Result<Message, Error> {
        let mut state = self.state();
        let mail = state.find(id)?;
        let Summary { id, folder, from, to, subject, date, .. } = (*mail.summary).clone();
        let [cc, bcc] = mail.copies.clone();
        let addresses = |line: &str| addressees(line).into_iter().map(|person| person.address).collect();
        let copied_to = addresses(&cc);
        Ok(Message {
            id,
            folder,
            from,
            to,
            cc,
            bcc,
            subject,
            date,
            body: mail.body.clone(),
            page: None,
            attachments: mail.attachments.clone(),
            files: mail.files.clone(),
            reply_to: mails::reply_to(&mail.summary.from.address),
            went_to: addresses(&mail.summary.to),
            copied_to,
            answers: mail.answers.clone(),
            instead_of: mail.instead_of.clone(),
            bold: mail.bold.clone(),
        })
    }

    fn attachment(&self, id: &str, at: usize) -> Result<Vec<u8>, Error> {
        let mut state = self.state();
        let file = state.find(id)?.attachments.get(at).ok_or(Error::Missing)?;
        Ok(format!("{} : fichier fictif", file.name).into_bytes())
    }

    fn change(&self, id: &str, change: Change) -> Result<Before, Error> {
        let mut state = self.state();
        let summary = Arc::make_mut(&mut state.find(id)?.summary);
        let before = Before {
            id: self.id(id),
            now: self.id(id),
            folder: summary.folder,
            seen: summary.seen,
            starred: summary.starred,
        };
        match change {
            Change::Seen(seen) => summary.seen = seen,
            Change::Starred(starred) => summary.starred = starred,
            Change::Move(folder) => summary.folder = folder,
        }
        Ok(before)
    }

    fn undo(&self, before: Before) -> Result<(), Error> {
        let mut state = self.state();
        let summary = Arc::make_mut(&mut state.find(&before.id.local)?.summary);
        (summary.folder, summary.seen, summary.starred) = (before.folder, before.seen, before.starred);
        Ok(())
    }

    fn save_draft(&self, id: Option<&str>, draft: Draft) -> Result<String, Error> {
        let mut state = self.state();
        let (id, starred) = match id {
            Some(id) => {
                let starred = state.find(id)?.summary.starred;
                state.mails.retain(|mail| mail.summary.id.local != id);
                (id.to_owned(), starred)
            }
            None => {
                state.made += 1;
                (format!("draft-{}", state.made), false)
            }
        };
        let answered = draft.answers.as_ref().and_then(|id| state.find(&id.local).ok()).map(|mail| mail.summary.thread);
        let summary = Summary {
            id: self.id(&id),
            folder: Role::Drafts,
            from: self.owner(),
            to: draft.to,
            subject: draft.subject,
            preview: preview(&draft.body),
            date: (self.clock)(),
            seen: true,
            starred,
            attached: !draft.files.is_empty(),
            thread: answered.unwrap_or_else(|| threads::key(&id)),
        };
        let at = state.mails.partition_point(|mail| mail.summary.date > summary.date);
        let attachments =
            draft.files.iter().map(|file| Attachment { name: file.name.clone(), bytes: file.bytes }).collect();
        let (copies, instead_of, answers) = ([draft.cc, draft.bcc], draft.instead_of, draft.answers);
        let mail = Mail {
            copies,
            instead_of,
            answers,
            files: draft.files,
            bold: draft.bold,
            ..Mail::new(summary, draft.body, attachments)
        };
        state.mails.insert(at, mail);
        Ok(id)
    }

    fn check(&self, draft: &Draft) -> Result<(), Error> {
        match [&draft.to, &draft.cc, &draft.bcc].iter().any(|line| line.contains('@')) {
            true => Ok(()),
            false => Err(Error::Refused("Il manque le destinataire.".into())),
        }
    }

    fn drop_draft(&self, id: &str) -> Result<(), Error> {
        self.state().mails.retain(|mail| mail.summary.id.local != id);
        Ok(())
    }

    fn send(&self, id: Option<&str>, draft: Draft) -> Result<(), Error> {
        let id = self.save_draft(id, draft)?;
        self.change(&id, Change::Move(Role::Sent)).map(drop)
    }

    fn exchange(&self, _: bool) -> Result<Exchange, Error> {
        if self.cut.load(Ordering::Relaxed) { Err(Error::Offline) } else { Ok(Exchange::default()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Place, Search};

    const NOW: i64 = 1_798_100_000;

    fn demo() -> Demo {
        Demo::new(1, || NOW)
    }

    fn query(place: Place) -> Query {
        Query { place, search: None, unread_only: false, keep: None, blocked: Arc::default() }
    }

    fn count(demo: &Demo, role: Role) -> (usize, usize) {
        let folder = demo.folders(&Blocked::new()).unwrap().into_iter().find(|folder| folder.role == role).unwrap();
        (folder.total, folder.unread)
    }

    #[test]
    fn mails_are_listed_from_the_latest_and_none_is_from_later() {
        let all = demo().list(&query(Place::Everywhere)).unwrap();
        assert!(all.len() > 10_000);
        assert!(all.is_sorted_by(|a, b| a.date >= b.date));
        assert!(all[0].date <= NOW);
        let ids: std::collections::HashSet<_> = all.iter().map(|mail| &mail.id).collect();
        assert_eq!(ids.len(), all.len());
    }

    /// Invented addresses only: these domains can belong to no one.
    #[test]
    fn no_address_can_be_a_real_one() {
        for mail in demo().list(&query(Place::Everywhere)).unwrap() {
            assert!(mail.from.address.ends_with(".example"), "{}", mail.from.address);
        }
    }

    #[test]
    fn a_search_wants_every_word_anywhere_in_the_mail() {
        let demo = demo();
        let find =
            |text: &str| demo.list(&Query { search: Some(Search::new(text)), ..query(Place::Everywhere) }).unwrap();
        let found = find("DEVIS cuisine");
        assert!(!found.is_empty() && found.len() < 20);
        assert_eq!(found, find("cuisine devis"));
        assert!(find("devis zzzz").is_empty());
    }

    #[test]
    fn a_move_can_be_taken_back() {
        let demo = demo();
        let first = demo.list(&query(Place::Folder(Role::Inbox))).unwrap()[0].clone();
        let (inbox, archive) = (count(&demo, Role::Inbox), count(&demo, Role::Archive));
        let before = demo.change(&first.id.local, Change::Move(Role::Archive)).unwrap();
        assert_eq!(count(&demo, Role::Inbox).0, inbox.0 - 1);
        assert_eq!(count(&demo, Role::Archive).0, archive.0 + 1);
        demo.undo(before).unwrap();
        assert_eq!((count(&demo, Role::Inbox), count(&demo, Role::Archive)), (inbox, archive));
        assert_eq!(demo.list(&query(Place::Folder(Role::Inbox))).unwrap()[0], first);
    }

    #[test]
    fn the_trash_is_out_of_searches_and_stars() {
        let demo = demo();
        let starred = demo.list(&query(Place::Starred)).unwrap()[0].clone();
        demo.change(&starred.id.local, Change::Move(Role::Trash)).unwrap();
        for place in [Place::Starred, Place::Everywhere] {
            assert!(!demo.list(&query(place)).unwrap().iter().any(|mail| mail.id == starred.id));
        }
    }

    #[test]
    fn the_open_mail_stays_among_the_unread_once_read() {
        let demo = demo();
        let unread = |keep: Option<MailId>| {
            demo.list(&Query { unread_only: true, keep, ..query(Place::Folder(Role::Inbox)) }).unwrap()
        };
        let before = unread(None);
        let id = before[0].id.clone();
        demo.change(&id.local, Change::Seen(true)).unwrap();
        assert_eq!(unread(None).len(), before.len() - 1);
        assert_eq!(unread(Some(id)).len(), before.len());
    }

    #[test]
    fn a_draft_is_saved_over_itself() {
        let demo = demo();
        let before = count(&demo, Role::Drafts).0;
        let draft = |body: &str| Draft {
            to: "lea@atelier.example".into(),
            subject: "Essai".into(),
            body: body.into(),
            ..Draft::default()
        };
        let id = demo.save_draft(None, draft("un")).unwrap();
        assert_eq!(demo.save_draft(Some(&id), draft("deux")).unwrap(), id);
        assert_eq!(count(&demo, Role::Drafts).0, before + 1);
        assert_eq!(demo.read(&id).unwrap().body, "deux");
        assert_eq!(demo.save_draft(Some("nowhere"), draft("")), Err(Error::Missing));
    }
}
