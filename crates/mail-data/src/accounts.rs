//! Several accounts as one: their mails together or apart, each change going
//! to the account that has the mail.
use crate::{
    Before, Blocked, Change, Draft, Error, Folder, Found, MailId, Mailbox, Message, Person, Place, Query, Request,
    Role, Search, Service, Summary, Thread,
    text::{fold, is_address},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

pub struct Accounts {
    boxes: Vec<Arc<dyn Mailbox>>,
    blocked: Mutex<Arc<Blocked>>,
    /// Where the blocked addresses are kept, one a line.
    file: Option<PathBuf>,
}

/// What a list shows, with the counts beside it.
pub struct Look {
    /// The folders of each account, by its number.
    pub folders: Vec<(u32, Vec<Folder>)>,
    /// The latest first. Of a search, those of each section, one after the
    /// other. A conversation is there once: as its latest mail, unread, starred
    /// or with a file as soon as one of its mails here is.
    pub items: Vec<Arc<Summary>>,
    /// The conversations among them, by the mail they are there as.
    pub threads: HashMap<MailId, Arc<Thread>>,
    /// Where each section of a search begins.
    pub sections: Vec<(usize, Found)>,
    /// Why an account is missing from it.
    pub problem: Option<Error>,
}

/// Those of each account together.
fn by_account<T: Clone>(all: &[T], account: impl Fn(&T) -> u32) -> BTreeMap<u32, Vec<T>> {
    let mut parts: BTreeMap<u32, Vec<T>> = BTreeMap::new();
    for one in all {
        parts.entry(account(one)).or_default().push(one.clone());
    }
    parts
}

impl Accounts {
    pub fn new(boxes: Vec<Arc<dyn Mailbox>>, file: Option<PathBuf>) -> Result<Self, Error> {
        let text = match file.as_ref().map(fs::read_to_string) {
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            Some(Ok(text)) => text,
            _ => String::new(),
        };
        let blocked: Blocked = text.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect();
        Ok(Self { boxes, blocked: Mutex::new(Arc::new(blocked)), file })
    }

    /// Who they are, by their numbers.
    pub fn owners(&self) -> Vec<(u32, Person)> {
        self.boxes.iter().map(|one| (one.number(), one.owner())).collect()
    }

    pub fn service(&self, account: u32) -> Option<Service> {
        self.of(account).ok()?.service()
    }

    /// Who the mails were exchanged with, those written to most often first:
    /// whoever only writes here comes after them, however many mails they send.
    /// The person's own addresses come last. The trash, the spam and the
    /// blocked senders are left out.
    pub fn people(&self) -> Vec<Person> {
        let query =
            Query { place: Place::Everywhere, search: None, unread_only: false, keep: None, blocked: Arc::default() };
        let mut own: Vec<Person> = self.owners().into_iter().map(|(_, owner)| owner).collect();
        // A mailbox that does not know whose it is says its address.
        own.iter_mut().filter(|owner| owner.name == owner.address).for_each(|owner| owner.name.clear());
        let is_own = |address: &str| own.iter().any(|owner| owner.address.eq_ignore_ascii_case(address));
        // By address: the person, and the mails written to them, then received.
        let mut known: HashMap<String, (Person, [usize; 2])> = HashMap::new();
        let written = self.boxes.iter().filter_map(|one| one.written_to().ok()).flatten().map(|person| (person, 0));
        let mails = self.look(None, query).items;
        let received = mails.iter().filter(|mail| !matches!(mail.folder, Role::Drafts | Role::Sent));
        for (person, way) in written.chain(received.map(|mail| (mail.from.clone(), 1))) {
            let address = person.address.to_lowercase();
            // Whoever writes a mail chooses its « From »: one that holds two
            // addresses would add the second unseen.
            if !is_address(&address) || is_own(&address) || is_unread(&address) {
                continue;
            }
            let (kept, count) = known.entry(address).or_insert_with(|| (person.clone(), [0; 2]));
            count[way] += 1;
            // Mails sent to a bare address do not tell the name.
            if kept.name.is_empty() || kept.name == kept.address {
                kept.name = person.name;
            }
        }
        let mut people: Vec<_> = known.into_values().collect();
        people.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.address.cmp(&b.address)));
        people.into_iter().map(|(person, _)| person).chain(own).collect()
    }

    pub fn of(&self, account: u32) -> Result<&dyn Mailbox, Error> {
        self.boxes.iter().find(|one| one.number() == account).map(|one| &**one).ok_or(Error::Missing)
    }

    fn blocked(&self) -> MutexGuard<'_, Arc<Blocked>> {
        self.blocked.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The mails of every account, or of `only` one. An account that fails
    /// does not hide the others. The blocked addresses are filled in here.
    pub fn look(&self, only: Option<u32>, mut query: Query) -> Look {
        query.blocked = self.blocked().clone();
        let mut look = Look {
            folders: Vec::new(),
            items: Vec::new(),
            threads: HashMap::new(),
            sections: Vec::new(),
            problem: None,
        };
        let mut found = Vec::new();
        for one in &self.boxes {
            let listed = only.is_none_or(|only| only == one.number());
            let answer = one
                .folders(&query.blocked)
                .and_then(|folders| Ok((folders, if listed { one.find(&query)? } else { Vec::new() })));
            match answer {
                Ok((folders, items)) => {
                    look.folders.push((one.number(), folders));
                    found.extend(items);
                }
                Err(error) => look.problem = Some(error),
            }
        }
        if let Some(near) = query.search.as_ref().filter(|_| found.is_empty()).and_then(Search::near) {
            query.search = Some(near);
            let boxes = self.boxes.iter().filter(|one| only.is_none_or(|only| only == one.number()));
            found = boxes.filter_map(|one| one.find(&query).ok()).flatten().collect();
        }
        // Only words tell one mail to be closer than another.
        let is_ranked = query.search.as_ref().is_some_and(|search| !search.anywhere.is_empty());
        found.sort_by_key(|(place, mail)| (is_ranked.then_some(*place), std::cmp::Reverse(mail.date)));
        for (at, (place, mail)) in found.into_iter().enumerate() {
            if is_ranked && look.sections.last().is_none_or(|(_, last)| *last != place) {
                look.sections.push((at, place));
            }
            look.items.push(mail);
        }
        if query.search.is_none()
            && let Place::Folder(folder) = query.place
            && query.place.has_threads()
        {
            self.gather(&mut look, folder, &query.blocked);
        }
        look
    }

    /// Makes one line of the mails of a same conversation.
    fn gather(&self, look: &mut Look, folder: Role, blocked: &Blocked) {
        let mut wanted: HashMap<u32, HashSet<u64>> = HashMap::new();
        for mail in &look.items {
            wanted.entry(mail.id.account).or_default().insert(mail.thread);
        }
        let mut threads: HashMap<(u32, u64), Vec<Arc<Summary>>> = HashMap::new();
        for (account, wanted) in wanted {
            // Else its mails are listed one by one.
            let Ok(mails) = self.of(account).and_then(|mailbox| mailbox.of_threads(&wanted, folder)) else { continue };
            for mail in mails.into_iter().filter(|mail| !mail.is_blocked(blocked)) {
                threads.entry((account, mail.thread)).or_default().push(mail);
            }
        }
        threads.retain(|_, mails| mails.len() > 1);
        let mut shown = HashSet::new();
        for mail in std::mem::take(&mut look.items) {
            let key = (mail.id.account, mail.thread);
            if !shown.insert(key) && threads.contains_key(&key) {
                continue;
            }
            let Some(mut all) = threads.get(&key).cloned() else {
                look.items.push(mail);
                continue;
            };
            all.sort_by_key(|mail| mail.date);
            // The read ones too when only the others are listed.
            let is_here = |mail: &&Arc<Summary>| mail.is_in(Place::Folder(folder), blocked);
            let here: Vec<_> = all.iter().rev().filter(is_here).cloned().collect();
            let Some(latest) = here.first() else {
                look.items.push(mail);
                continue;
            };
            let line = Summary {
                seen: here.iter().all(|mail| mail.seen),
                starred: here.iter().any(|mail| mail.starred),
                attached: here.iter().any(|mail| mail.attached),
                ..(**latest).clone()
            };
            look.threads.insert(line.id.clone(), Arc::new(Thread { here, all }));
            look.items.push(Arc::new(line));
        }
    }

    /// The mails of the conversation this one is in, the oldest first: itself
    /// alone when it is in none.
    pub fn conversation(&self, id: &MailId, folder: Role) -> Result<Vec<Arc<Summary>>, Error> {
        let mailbox = self.of(id.account)?;
        let Some(thread) = mailbox.thread(&id.local)? else { return Ok(Vec::new()) };
        let blocked = self.blocked().clone();
        let mut mails = mailbox.of_threads(&HashSet::from([thread]), folder)?;
        mails.retain(|mail| mail.id == *id || !mail.is_blocked(&blocked));
        mails.sort_by_key(|mail| mail.date);
        Ok(mails)
    }

    /// The mails that the inbox of an account got since then, in epoch seconds,
    /// each with whether its sender is blocked.
    pub fn inbox_since(&self, account: u32, since: i64) -> Result<Vec<(Arc<Summary>, bool)>, Error> {
        let place = Place::Folder(Role::Inbox);
        let query = Query { place, search: None, unread_only: false, keep: None, blocked: Arc::default() };
        let mails = self.of(account)?.find(&query)?.into_iter().map(|(_, mail)| mail);
        let blocked = self.blocked().clone();
        Ok(mails
            .filter(|mail| mail.date >= since)
            .map(|mail| {
                let is_blocked = mail.is_blocked(&blocked);
                (mail, is_blocked)
            })
            .collect())
    }

    pub fn read(&self, id: &MailId) -> Result<Message, Error> {
        self.of(id.account)?.read(&id.local)
    }

    /// The part of a mail found by its text that holds what is searched.
    pub fn passage(&self, id: &MailId, search: &Search) -> Result<Option<String>, Error> {
        self.of(id.account)?.passage(&id.local, &search.anywhere)
    }

    pub fn attachment(&self, id: &MailId, at: usize) -> Result<Vec<u8>, Error> {
        self.of(id.account)?.attachment(&id.local, at)
    }

    pub fn change(&self, id: &MailId, change: Change) -> Result<Before, Error> {
        self.of(id.account)?.change(&id.local, change)
    }

    pub fn undo(&self, before: Before) -> Result<(), Error> {
        self.of(before.id.account)?.undo(before)
    }

    /// The same change to many mails, with what became of each, in no order.
    pub fn change_all(&self, ids: &[MailId], change: Change) -> Vec<Result<Before, Error>> {
        let mut outcomes = Vec::new();
        for (account, ids) in by_account(ids, |id| id.account) {
            let locals: Vec<String> = ids.into_iter().map(|id| id.local).collect();
            outcomes.extend(match self.of(account) {
                Ok(mailbox) => mailbox.change_all(&locals, change),
                Err(error) => locals.iter().map(|_| Err(error.clone())).collect(),
            });
        }
        outcomes
    }

    /// Takes many changes back. An account that fails does not hold the others.
    pub fn undo_all(&self, before: &[Before]) -> Result<(), Error> {
        let mut problem = None;
        for (account, before) in by_account(before, |before| before.id.account) {
            problem = problem.or(self.of(account).and_then(|mailbox| mailbox.undo_all(before)).err());
        }
        problem.map_or(Ok(()), Err)
    }

    /// Saves over the draft `id`, or a new one, in the account it is `from`.
    pub fn save_draft(&self, id: Option<&MailId>, from: u32, draft: Draft) -> Result<MailId, Error> {
        let here = id.filter(|id| id.account == from);
        let local = self.of(from)?.save_draft(here.map(|id| &*id.local), draft)?;
        self.drop_moved(id, from)?;
        Ok(MailId { account: from, local })
    }

    pub fn drop_draft(&self, id: &MailId) -> Result<(), Error> {
        self.of(id.account)?.drop_draft(&id.local)
    }

    /// Keeps a mail about to be sent among the drafts, if it can be.
    pub fn hold(&self, id: Option<&MailId>, from: u32, draft: Draft) -> Result<MailId, Error> {
        self.of(from)?.check(&draft)?;
        self.save_draft(id, from, draft)
    }

    /// Takes the mail to send `from` this account, which was the draft `id`.
    pub fn send(&self, id: Option<&MailId>, from: u32, draft: Draft) -> Result<(), Error> {
        let here = id.filter(|id| id.account == from);
        self.of(from)?.send(here.map(|id| &*id.local), draft)?;
        // It is leaving: a draft left behind is no reason to say otherwise, and
        // have it sent twice.
        let _ = self.drop_moved(id, from);
        Ok(())
    }

    /// The mails that agents ask to send. Answers at once.
    pub fn requests(&self) -> Vec<Request> {
        self.boxes.iter().flat_map(|one| one.requests()).collect()
    }

    /// A draft that changed account is no longer in the one it was in.
    fn drop_moved(&self, id: Option<&MailId>, from: u32) -> Result<(), Error> {
        match id.filter(|id| id.account != from) {
            Some(id) => self.change(id, Change::Move(Role::Trash)).map(drop),
            None => Ok(()),
        }
    }

    /// Keeps the mails of this address out of the inbox, or no longer.
    pub fn block(&self, address: &str, on: bool) -> Result<(), Error> {
        let address = address.trim().to_lowercase();
        if on && (address.is_empty() || self.boxes.iter().any(|one| one.owner().address.to_lowercase() == address)) {
            return Err(Error::Refused("Cette adresse ne peut pas être bloquée.".into()));
        }
        let mut blocked = self.blocked();
        let mut now = Blocked::clone(&blocked);
        if on {
            now.insert(address)
        } else {
            now.remove(&address)
        };
        if let Some(file) = &self.file {
            let mut lines: Vec<&str> = now.iter().map(String::as_str).collect();
            lines.sort_unstable();
            // Whole or not at all: a cut leaves the previous file.
            let partial = file.with_extension("partiel");
            fs::write(&partial, lines.join("\n"))?;
            fs::rename(&partial, file)?;
        }
        *blocked = Arc::new(now);
        Ok(())
    }
}

/// Whether it says of itself that no one reads what it gets.
fn is_unread(address: &str) -> bool {
    let name: String = address.split('@').next().unwrap_or_default().chars().filter(|c| c.is_alphanumeric()).collect();
    ["noreply", "donotreply", "nepasrepondre"].iter().any(|word| name.contains(word))
}

/// The people of a « To » line: `Léa <lea@a.example>, jean@b.example`.
pub(crate) fn addressees(line: &str) -> Vec<Person> {
    let one = |part: &str| {
        let (name, address) = match part.split_once('<') {
            Some((name, rest)) => (name.trim().trim_matches('"'), rest.trim_end_matches('>').trim()),
            None => ("", part.trim()),
        };
        Person { name: name.trim().to_owned(), address: address.to_owned() }
    };
    line.split([',', ';']).map(one).filter(|person| !person.address.is_empty()).collect()
}

/// Those a few letters may mean, accents and case ignored: the start of the
/// address first, then of the name, then of any word in them, then any part of
/// what is before the « @ » of the address.
pub fn suggest<'a>(people: &'a [Person], typed: &str, most: usize) -> Vec<&'a Person> {
    let typed = fold(typed.trim());
    if typed.is_empty() {
        return Vec::new();
    }
    let rank = |person: &Person| {
        let (name, address) = (fold(&person.name), fold(&person.address));
        let in_word =
            |text: &str| text.match_indices(&typed).any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric));
        // One letter is in every address.
        let inside =
            || typed.chars().count() > 1 && address.split('@').next().is_some_and(|user| user.contains(&typed));
        match () {
            () if address.starts_with(&typed) => Some(0),
            () if name.starts_with(&typed) => Some(1),
            () if in_word(&name) || in_word(&address) => Some(2),
            () if inside() => Some(3),
            () => None,
        }
    };
    let mut found: Vec<_> = people.iter().filter_map(|person| Some((rank(person)?, person))).collect();
    // Those of a same rank stay in their order.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, person)| person).take(most).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Place, demo::Demo};

    fn accounts(file: Option<PathBuf>) -> Accounts {
        let boxes = [1, 2].map(|number| Arc::new(Demo::new(number, || 1_798_100_000)) as Arc<dyn Mailbox>);
        Accounts::new(boxes.into(), file).unwrap()
    }

    fn look(accounts: &Accounts, only: Option<u32>, place: Place) -> Look {
        let query = Query { place, search: None, unread_only: false, keep: None, blocked: Arc::default() };
        accounts.look(only, query)
    }

    fn unread(look: &Look, account: u32) -> usize {
        let (_, folders) = look.folders.iter().find(|(number, _)| *number == account).unwrap();
        folders.iter().find(|folder| folder.role == Role::Inbox).unwrap().unread
    }

    #[test]
    fn the_mails_are_together_or_of_one_account() {
        let accounts = accounts(None);
        let inbox = Place::Folder(Role::Inbox);
        let all = look(&accounts, None, inbox);
        assert!(all.items.is_sorted_by(|a, b| a.date >= b.date));
        assert!([1, 2].iter().all(|number| all.items[..10].iter().any(|mail| mail.id.account == *number)));
        let [one, two] = [1, 2].map(|number| look(&accounts, Some(number), inbox));
        assert!(two.items.iter().all(|mail| mail.id.account == 2));
        assert_eq!(all.items.len(), one.items.len() + two.items.len());
        // The counts are those of every account all the same.
        assert_eq!(two.folders.len(), 2);
    }

    #[test]
    fn a_conversation_is_one_line_in_a_folder() {
        let demo = Arc::new(Demo::new(1, || 1_798_100_000));
        let accounts = Accounts::new(vec![demo.clone() as Arc<dyn Mailbox>], None).unwrap();
        let inbox = Place::Folder(Role::Inbox);
        let of = |look: &Look, subject: &str| {
            let mut found = look.items.iter().filter(|mail| mail.subject.contains(subject));
            let line = found.next().cloned();
            assert!(found.next().is_none(), "{subject}");
            line.map(|line| (line.clone(), look.threads.get(&line.id).cloned()))
        };
        let look_at = |place, unread_only| {
            accounts.look(None, Query { place, search: None, unread_only, keep: None, blocked: Arc::default() })
        };
        let ids = |mails: &[Arc<Summary>]| mails.iter().map(|mail| mail.id.local.clone()).collect::<Vec<_>>();
        let all = ["exchange-0-0", "exchange-0-1", "exchange-0-2", "exchange-0-3"];
        for unread_only in [false, true] {
            let look = look_at(inbox, unread_only);
            let (line, thread) = of(&look, "montagne").unwrap();
            let thread = thread.unwrap();
            assert_eq!(
                (ids(&thread.here), ids(&thread.all)),
                (vec![all[3].into(), all[1].into()], all.map(String::from).into())
            );
            assert!(line.id == thread.here[0].id && !line.seen);
            assert_eq!(of(&look, "rentrée").is_some(), !unread_only);
            assert!(look.items.iter().all(|mail| look.threads.get(&mail.id).is_none_or(|thread| thread.all.len() > 1)));
        }
        // Where mails are looked for one by one, they are.
        let query = Query {
            place: Place::Everywhere,
            search: Some(Search::new("objet:montagne")),
            unread_only: false,
            keep: None,
            blocked: Arc::default(),
        };
        let look = accounts.look(None, query);
        assert_eq!((look.items.len(), look.threads.len()), (4, 0));
        // From the folder of its answers, the same conversation.
        assert_eq!(of(&look_at(Place::Folder(Role::Sent), false), "montagne").unwrap().1.unwrap().here.len(), 2);

        // One put in the trash, or from someone blocked, is no longer in it.
        let id = |local: &str| MailId { account: 1, local: local.into() };
        accounts.change(&id(all[1]), Change::Move(Role::Trash)).unwrap();
        assert_eq!(ids(&of(&look_at(inbox, false), "montagne").unwrap().1.unwrap().all), [all[0], all[2], all[3]]);
        accounts.block("samir@ouali.example", true).unwrap();
        assert_eq!(of(&look_at(inbox, false), "rentrée").unwrap().1.unwrap().all.len(), 2);
        assert_eq!(ids(&accounts.conversation(&id(all[2]), Role::Inbox).unwrap()), [all[0], all[2], all[3]]);
    }

    #[test]
    fn the_people_written_to_are_suggested_first() {
        let accounts = accounts(None);
        let draft = Draft { to: "Zoé Martin <zoe@nord.example>, lea.b@sud.example".into(), ..Draft::default() };
        for _ in 0..200 {
            accounts.send(None, 1, draft.clone()).unwrap();
        }
        let people = accounts.people();
        let own = |person: &Person| ["moi@boite.example", "contact@mon-atelier.example"].contains(&&*person.address);
        assert_eq!(people.iter().position(own), Some(people.len() - 2));
        let find = |typed: &str| suggest(&people, typed, 3).into_iter().map(|one| &*one.address).collect::<Vec<_>>();
        assert_eq!(find("zoe")[0], "zoe@nord.example");
        assert_eq!(find("MARTIN Z").len(), 0);
        assert_eq!(find("lea")[0], "lea.b@sud.example");
        assert!(find("lea").len() > 1);
        assert!(is_unread("no-reply@shop.example") && is_unread("ne_pas_repondre@shop.example"));
        assert!(!is_unread("reply@shop.example"));
        // Not in the middle of a name, and nothing typed suggests no one.
        assert!(!find("artin").contains(&"zoe@nord.example"));
        assert!(find(" ").is_empty());
    }

    #[test]
    fn the_start_of_an_address_comes_before_a_name() {
        let person = |name: &str, address: &str| Person { name: name.into(), address: address.into() };
        let people = [
            person("Service Paulo", "x1@shop.example"),
            person("Paul Durand", "pdurand@sud.example"),
            person("Jean", "jean.paul@sud.example"),
            person("", "contactpaul@nord.example"),
            person("Zoé", "paulette@nord.example"),
        ];
        let find = |typed: &str| suggest(&people, typed, 9).into_iter().map(|one| &*one.address).collect::<Vec<_>>();
        let all = ["paulette@nord.example", "pdurand@sud.example", "x1@shop.example", "jean.paul@sud.example"];
        assert_eq!(find("paul")[..4], all);
        assert_eq!((find("paul").len(), find("PDUR")), (5, vec!["pdurand@sud.example"]));
        assert_eq!(find("pdurand@su"), ["pdurand@sud.example"]);
        // A name is wanted from its start, and so is what comes after the « @ ».
        assert_eq!((find("urand"), find("hop").len()), (vec!["pdurand@sud.example"], 0));
    }

    #[test]
    fn a_search_shows_who_before_what_is_said() {
        let accounts = accounts(None);
        let find = |typed: &str| {
            let query = Query {
                place: Place::Everywhere,
                search: Some(Search::new(typed)),
                unread_only: false,
                keep: None,
                blocked: Arc::default(),
            };
            accounts.look(None, query)
        };
        let look = find("suivi");
        let starts: Vec<usize> = look.sections.iter().map(|(at, _)| *at).collect();
        assert_eq!((starts[0], look.sections[0].1), (0, Found::People));
        let who = |mail: &Summary| fold(&format!("{} {} {}", mail.from.name, mail.from.address, mail.to));
        assert!(starts.len() > 1, "{:?}", look.sections);
        assert!(look.items[..starts[1]].iter().all(|mail| who(mail).contains("suivi")));
        for (at, _) in &look.sections {
            let end = starts.iter().find(|start| *start > at).copied().unwrap_or(look.items.len());
            assert!(look.items[*at..end].is_sorted_by(|a, b| a.date >= b.date));
        }
        assert_eq!(find("fontenel").sections, [(0, Found::Near)]);
        // Nothing to rank: by day, as anywhere else.
        let look = find("de:léa");
        assert!(look.sections.is_empty() && !look.items.is_empty());
    }

    #[test]
    fn a_change_goes_to_the_account_of_the_mail() {
        let accounts = accounts(None);
        let mail = look(&accounts, Some(2), Place::Folder(Role::Inbox)).items[0].clone();
        accounts.change(&mail.id, Change::Move(Role::Trash)).unwrap();
        let trash = Place::Folder(Role::Trash);
        assert!(look(&accounts, Some(2), trash).items.iter().any(|one| one.id == mail.id));
        assert!(!look(&accounts, Some(1), trash).items.iter().any(|one| one.subject == mail.subject));
    }

    #[test]
    fn a_draft_can_change_account() {
        let accounts = accounts(None);
        let draft = Draft { to: "lea@atelier.example".into(), subject: "Essai".into(), ..Draft::default() };
        let count = |number| look(&accounts, Some(number), Place::Folder(Role::Drafts)).items.len();
        let before = [count(1), count(2)];
        let first = accounts.save_draft(None, 1, draft.clone()).unwrap();
        let second = accounts.save_draft(Some(&first), 2, draft.clone()).unwrap();
        assert_eq!((second.account, [count(1), count(2)]), (2, [before[0], before[1] + 1]));
        accounts.send(Some(&second), 1, draft).unwrap();
        assert_eq!([count(1), count(2)], before);
        assert_eq!(look(&accounts, Some(1), Place::Folder(Role::Sent)).items[0].subject, "Essai");
    }

    #[test]
    fn a_blocked_sender_is_out_of_the_inbox_until_unblocked() {
        let file = std::env::temp_dir().join(format!("mail-bloques-{}.txt", std::process::id()));
        let first = accounts(Some(file.clone()));
        let inbox = Place::Folder(Role::Inbox);
        let before = look(&first, None, inbox);
        let mail = before.items.iter().find(|mail| !mail.seen).unwrap().clone();
        first.block(&mail.from.address.to_uppercase(), true).unwrap();
        // After a restart too.
        let again = accounts(Some(file.clone()));
        for accounts in [&first, &again] {
            let now = look(accounts, None, inbox);
            assert!(!now.items.iter().any(|one| one.from == mail.from));
            assert!(unread(&now, mail.id.account) < unread(&before, mail.id.account));
            assert!(!look(accounts, None, Place::Everywhere).items.iter().any(|one| one.id == mail.id));
            assert!(look(accounts, None, Place::Blocked).items.iter().any(|one| one.id == mail.id));
        }
        again.block(&mail.from.address, false).unwrap();
        assert_eq!(look(&again, None, inbox).items.len(), before.items.len());
        assert!(matches!(again.block("moi@boite.example", true), Err(Error::Refused(_))));
        fs::remove_file(file).unwrap();
    }
}
