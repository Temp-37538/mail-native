//! The mails that arrive, and what Windows says of them.
use mail_data::{Accounts, Folder, MailId, Summary, code::code, text::short_line};
use std::{
    collections::{HashMap, hash_map::Entry},
    mem,
    sync::{Arc, Mutex},
};
use zgx::platform::Notification;

/// No older mail is told: it comes with a longer period, or a folder put back.
const RECENT: i64 = 7 * 24 * 60 * 60;
/// More mails than this at once are told together.
const MOST: usize = 3;
/// How many senders are named then.
const NAMED: usize = 4;
const LONGEST_NAME: usize = 60;
const LONGEST_SUBJECT: usize = 90;
/// All that is kept of it: Windows cuts what does not fit.
const LONGEST_PREVIEW: usize = 160;
/// The tag of the one that tells several mails.
const TOGETHER: &str = "reception";
/// Windows cuts a longer tag.
const LONGEST_TAG: usize = 64;

/// The mails of an inbox already known, with their dates.
type Known = HashMap<MailId, i64>;

/// What is known of the inbox of an account.
#[derive(Default)]
enum Memory {
    /// Never looked at since the start.
    #[default]
    Nothing,
    /// The account was just added: its first reception tells nothing.
    New,
    Known(Known),
}

/// Tells the mails that an exchange brought from those that were there.
#[derive(Default)]
pub struct Arrivals(Mutex<Memory>);

impl Arrivals {
    /// Before an exchange: what is already there is not new.
    pub fn look(&self, accounts: &Accounts, account: u32, now: i64) {
        let mut memory = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !matches!(*memory, Memory::Nothing) {
            return;
        }
        let Ok(mailbox) = accounts.of(account) else { return };
        let is_empty = |folders: Vec<Folder>| folders.iter().all(|folder| folder.total == 0);
        *memory =
            match (mailbox.folders(&Default::default()).map(is_empty), accounts.inbox_since(account, now - RECENT)) {
                (Ok(true), _) => Memory::New,
                (Ok(false), Ok(mails)) => {
                    Memory::Known(mails.into_iter().map(|(mail, _)| (mail.id.clone(), mail.date)).collect())
                }
                _ => return,
            };
    }

    /// After one that went well: the new mails not read yet, the oldest first.
    pub fn take(&self, accounts: &Accounts, account: u32, now: i64) -> Vec<Arc<Summary>> {
        let mut memory = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Ok(mails) = accounts.inbox_since(account, now - RECENT) else { return Vec::new() };
        let (mut known, tells) = match mem::take(&mut *memory) {
            Memory::Known(known) => (known, true),
            _ => (Known::new(), false),
        };
        let mut arrived = Vec::new();
        for (mail, is_blocked) in mails {
            // One that left the inbox may come back: it stays known.
            if let Entry::Vacant(entry) = known.entry(mail.id.clone()) {
                entry.insert(mail.date);
                if tells && !mail.seen && !is_blocked {
                    arrived.push(mail);
                }
            }
        }
        known.retain(|_, date| *date >= now - RECENT);
        *memory = Memory::Known(known);
        arrived.sort_by_key(|mail| mail.date);
        arrived
    }
}

/// What Windows shows, and the code that its button copies.
#[derive(Clone)]
pub struct Notice {
    pub shown: Notification,
    pub code: Option<String>,
}

/// What to say of these mails, the oldest first. Reads those told alone.
pub fn notices(accounts: &Accounts, mails: &[Arc<Summary>]) -> Vec<Notice> {
    match mails.len() {
        0 => Vec::new(),
        1..=MOST => mails.iter().map(|mail| Notice { shown: alone(mail), code: brought(accounts, mail) }).collect(),
        _ => vec![Notice { shown: together(mails), code: None }],
    }
}

/// The code to sign in that a mail brings.
fn brought(accounts: &Accounts, mail: &Summary) -> Option<String> {
    code(&mail.subject, &accounts.read(&mail.id).ok()?.body)
}

fn name(mail: &Summary) -> String {
    let name = if mail.from.name.trim().is_empty() { &mail.from.address } else { &mail.from.name };
    short_line(name, LONGEST_NAME)
}

fn alone(mail: &Summary) -> Notification {
    let subject = match mail.subject.trim() {
        "" => "(sans objet)".to_owned(),
        subject => short_line(subject, LONGEST_SUBJECT),
    };
    let body = format!("{subject}\n{}", short_line(&mail.preview, LONGEST_PREVIEW));
    Notification::new(name(mail), body.trim_end()).tag(tag(&mail.id))
}

fn together(mails: &[Arc<Summary>]) -> Notification {
    let mut names: Vec<String> = Vec::new();
    for name in mails.iter().rev().map(|mail| name(mail)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len() > NAMED;
    names.truncate(NAMED);
    let body = names.join(", ") + if more { "…" } else { "" };
    // Each account has its own.
    let account = mails.first().map_or(0, |mail| mail.id.account);
    Notification::new(format!("{} nouveaux mails", mails.len()), body).tag(format!("{TOGETHER} {account}"))
}

fn tag(id: &MailId) -> String {
    let tag = format!("{} {}", id.account, id.local);
    if tag.chars().count() > LONGEST_TAG { format!("{TOGETHER} {}", id.account) } else { tag }
}

/// The mail that a notification is about. None for several: the inbox has them.
pub fn told(tag: &str) -> Option<MailId> {
    let (account, local) = tag.split_once(' ')?;
    Some(MailId { account: account.parse().ok()?, local: local.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock;
    use mail_data::{Change, Mailbox, Person, Role, demo::Demo};

    fn mail(number: usize, name: &str) -> Arc<Summary> {
        Arc::new(Summary {
            id: MailId { account: 1, local: format!("{number}@compte/imap/INBOX") },
            folder: Role::Inbox,
            from: Person { name: name.into(), address: "lea@atelier.example".into() },
            to: String::new(),
            subject: "Plans".into(),
            preview: "Bonjour".into(),
            date: 0,
            seen: false,
            starred: false,
            attached: false,
            thread: 0,
        })
    }

    #[test]
    fn only_mails_that_come_not_read_from_someone_not_blocked_are_told() {
        let demo = Arc::new(Demo::new(1, clock::now));
        let accounts = Accounts::new(vec![demo.clone() as Arc<dyn Mailbox>], None).unwrap();
        let (now, arrivals) = (clock::now(), Arrivals::default());
        let arrive = |subject: &str, address: &str, age| demo.arrive(subject, address, now - age);
        arrive("Avant", "lea@atelier.example", 60);
        arrivals.look(&accounts, 1, now);
        assert!(arrivals.take(&accounts, 1, now).is_empty());

        accounts.block("pub@boutique.example", true).unwrap();
        let read = arrive("Lu ailleurs", "lea@atelier.example", 50);
        demo.change(&read, Change::Seen(true)).unwrap();
        arrive("Pub", "pub@boutique.example", 40);
        arrive("Ancien", "lea@atelier.example", 2 * RECENT);
        arrive("Second", "lea@atelier.example", 10);
        let first = arrive("Premier", "lea@atelier.example", 30);
        let told = arrivals.take(&accounts, 1, now);
        assert_eq!(told.iter().map(|mail| &*mail.subject).collect::<Vec<_>>(), ["Premier", "Second"]);

        // Neither twice, nor when put back, not read, or no longer blocked.
        demo.change(&first, Change::Move(Role::Archive)).unwrap();
        assert!(arrivals.take(&accounts, 1, now).is_empty());
        demo.change(&first, Change::Move(Role::Inbox)).unwrap();
        demo.change(&read, Change::Seen(false)).unwrap();
        accounts.block("pub@boutique.example", false).unwrap();
        assert!(arrivals.take(&accounts, 1, now).is_empty());
    }

    #[test]
    fn an_account_just_added_tells_nothing_of_its_first_mails() {
        let demo = Arc::new(Demo::empty(1, clock::now));
        let accounts = Accounts::new(vec![demo.clone() as Arc<dyn Mailbox>], None).unwrap();
        let (now, arrivals) = (clock::now(), Arrivals::default());
        arrivals.look(&accounts, 1, now);
        demo.arrive("Un", "lea@atelier.example", now);
        // Its first exchange was cut: the next one is still the first.
        arrivals.look(&accounts, 1, now);
        demo.arrive("Deux", "lea@atelier.example", now);
        assert!(arrivals.take(&accounts, 1, now).is_empty());
        demo.arrive("Trois", "lea@atelier.example", now);
        assert_eq!(arrivals.take(&accounts, 1, now).len(), 1);
    }

    #[test]
    fn a_few_mails_are_told_one_by_one_and_many_together() {
        let demo = Arc::new(Demo::new(1, clock::now));
        let accounts = Accounts::new(vec![demo as Arc<dyn Mailbox>], None).unwrap();
        let few: Vec<_> =
            notices(&accounts, &[mail(1, "Léa"), mail(2, "")]).into_iter().map(|notice| notice.shown).collect();
        assert_eq!(few.iter().map(|one| &*one.title).collect::<Vec<_>>(), ["Léa", "lea@atelier.example"]);
        assert_eq!(few[0].body, "Plans\nBonjour");
        assert_eq!(told(few[0].tag.as_ref().unwrap()), Some(mail(1, "").id.clone()));

        let many: Vec<_> = ["Jean", "Léa", "Ana", "Léa"].iter().enumerate().map(|(at, name)| mail(at, name)).collect();
        let [Notice { shown: one, .. }] = &notices(&accounts, &many)[..] else { panic!("une seule") };
        assert_eq!((&*one.title, &*one.body), ("4 nouveaux mails", "Léa, Ana, Jean"));
        assert_eq!(told(one.tag.as_ref().unwrap()), None);
    }

    #[test]
    fn the_code_of_a_mail_comes_with_its_notification() {
        let demo = Arc::new(Demo::new(1, clock::now));
        let accounts = Accounts::new(vec![demo.clone() as Arc<dyn Mailbox>], None).unwrap();
        let (now, arrivals) = (clock::now(), Arrivals::default());
        arrivals.look(&accounts, 1, now);
        demo.arrive("482 913 est ton code de connexion", "lea@atelier.example", now - 1);
        demo.arrive("Devis 482913", "lea@atelier.example", now);
        let notices = notices(&accounts, &arrivals.take(&accounts, 1, now));
        assert_eq!(notices.iter().map(|notice| notice.code.as_deref()).collect::<Vec<_>>(), [Some("482913"), None]);
    }
}
