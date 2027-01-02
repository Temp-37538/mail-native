//! What the screens share: the mailbox, what is listed, the mail open.
use crate::{
    arrivals::{self, Arrivals, Notice},
    clock,
    conversation::{self, Opened},
    files,
    layout::Layout,
    pen::Pen,
    preferences::Preferences,
    reply,
    sheet::{Sheet, Target},
    signing,
    tasks::Tasks,
    toaster::{Kind, Toast, Toasts},
    ui::thousands,
};
use mail_data::{
    Accounts, Before, Bold, Change, Draft, Error, Exchange, Folder, Found, Joined, MailId, Message, Person, Place,
    Query, Request, Role, Search, Service, Summary, Thread, accounts::Look,
};
use mail_store::{Period, Signature};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, HashSet},
    ops::Deref,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use zgx::{
    background::BackgroundPool,
    compose::{NodeHandle, RowAlign},
    image::ImageData,
    input::Modifiers,
    platform::{FilePicker, PlatformService},
    reactive::{Runtime, Signal},
};

/// Clones the named handles for a closure to own.
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

/// How long a mail stays open before it counts as read: those the arrows only
/// pass by do not.
const READ_AFTER: Duration = Duration::from_millis(600);
/// How long after a change it goes to the server: several leave together.
const TELL_AFTER: Duration = Duration::from_millis(1500);
/// How often new mails are asked for.
const ASK_EVERY: Duration = Duration::from_secs(60);
/// The same while the server tells of those of the inbox: for the other
/// folders, and in case the server forgets.
const ASK_LISTENING: Duration = Duration::from_secs(5 * 60);
/// How often agents that ask for them too, and the server, are heard.
const HEAR_EVERY: Duration = Duration::from_secs(1);
/// An exchange that is long, over many mails, is not done again before this many
/// times what it took, nor so late that agents would think the window closed.
const REST: u32 = 9;
const REST_MOST: Duration = Duration::from_secs(100);
/// How long the same press of Escape can be said again.
const ONE_PRESS: Duration = Duration::from_millis(10);
/// Why Microsoft takes no mail from here, for a recent account mostly.
const BLOCKED: &str =
    "Microsoft n'autorise pas cette boîte à envoyer depuis une autre appli que la sienne. Envoie depuis outlook.com.";
/// How often what is being written is saved.
const KEEP_EVERY: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(5) };
/// How often an app that is to close looks whether its mails have left.
const CLOSE_EVERY: Duration = Duration::from_millis(100);
/// How often what arrives is shown, the first time.
const SHOW_EVERY: Duration = Duration::from_secs(3);
/// A place, for all the accounts or for one.
type Shelf = (Place, Option<u32>);

/// How many places the mouse goes back through.
const TRAIL_MAX: usize = 50;
/// How many changes can be taken back.
const UNDO_MAX: usize = 50;

const FAILED: &str = "L'action a échoué";

/// More mails than this do not move before the person says so again.
const MANY: usize = 50;

/// The title over an answer.
const ANSWER: &str = "Répondre";
const ANSWER_ALL: &str = "Répondre à tous";

/// A mail being written.
pub struct Writing {
    pub title: &'static str,
    /// The draft that was opened.
    id: Option<MailId>,
    start: Draft,
    /// Where it is kept, for the worker thread alone: what is asked there is
    /// done in order, and each finds what the one before left.
    kept: Arc<Mutex<Kept>>,
    /// What it was when last saved, and in which account.
    saved: RefCell<(Option<u32>, Draft)>,
    /// Whether it was saved by itself since it is open.
    is_kept: Cell<bool>,
    /// Being saved by itself: the next time waits for it.
    saving: Cell<bool>,
    /// Whether `problem` is that it could not be.
    is_unsaved: Cell<bool>,
    /// The account it leaves from.
    pub from: Signal<u32>,
    pub to: Signal<String>,
    pub cc: Signal<String>,
    /// Those the others are not told of.
    pub bcc: Signal<String>,
    pub subject: Signal<String>,
    pub body: Signal<String>,
    /// The parts of the text in bold.
    pub bold: Signal<Bold>,
    /// What it was signed with, and for which address.
    signed: RefCell<(u32, Signature)>,
    /// The files that go with it.
    pub files: Signal<Vec<Joined>>,
    /// How many times some are being copied, to go with it.
    pub joining: Signal<usize>,
    /// Why it could not be sent.
    pub problem: Signal<Option<String>>,
    /// Being handed over: a second press sends nothing more.
    leaving: Cell<bool>,
}

/// A mail found by its text, and where to show the part that was found: empty
/// when its text does not hold it.
type Awaited = (MailId, Arc<Search>, Signal<Option<String>>);

/// Mails about to move.
#[derive(Debug, Clone, PartialEq)]
pub struct Moving {
    pub mails: Vec<Arc<Summary>>,
    pub to: Role,
    /// What is said once it is done, for one and for several.
    done: [&'static str; 2],
}

/// The parts of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settings {
    Accounts,
    General,
    Agents,
    Keys,
}

/// A mail that can still be taken back: it leaves at the end of its delay.
struct Held {
    number: u64,
    title: &'static str,
    /// The draft it is meanwhile, once saved.
    id: Option<MailId>,
    from: u32,
    draft: Draft,
    /// The message that counts its time.
    toast: Cell<u64>,
}

/// The ways out of the mails, to the connection screen.
pub struct Exits {
    pub add: Rc<dyn Fn(Service)>,
    /// These are about the account of a number.
    pub sign_in: Rc<dyn Fn(u32)>,
    pub leave: Rc<dyn Fn(u32)>,
    /// Takes everything off this computer.
    pub erase: Rc<dyn Fn()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnlyHere {
    pub drafts: usize,
    pub unsent: usize,
    pub writing: bool,
}

/// An account, and where it is with its server.
pub struct Line {
    pub number: u32,
    pub owner: Person,
    pub service: Option<Service>,
    /// A letter that no other account has.
    pub mark: String,
    /// Whether its service is enough to tell it from the others.
    pub alone: bool,
    /// For what waits on its server.
    courier: BackgroundPool,
    pub link: Signal<Link>,
    pub exchanging: Signal<bool>,
    /// The mails still to leave.
    pub waiting: Signal<usize>,
    /// The changes the server did not take, at the last whole exchange.
    held: Cell<usize>,
    /// Whether the person knows that this mailbox may not send from here.
    blocked: Cell<bool>,
    /// What to do once the exchange under way ends: nothing, or another one,
    /// whole or not.
    next: Cell<Option<bool>>,
    /// A change waits to be told to the server.
    telling: Cell<bool>,
    /// Older mails are still to come: another exchange follows.
    goes_on: Cell<bool>,
    /// Since when the mails are here, while older ones are to come.
    pub since: Signal<Option<i64>>,
    /// When new mails are next asked for.
    rests: Cell<Option<Instant>>,
    /// When they were last asked for.
    asked: Cell<Option<Instant>>,
    /// The mails of its inbox that are not new.
    arrivals: Arc<Arrivals>,
}

/// The first letter of each address, else the next one no other has.
fn marks(addresses: &[&str]) -> Vec<String> {
    let mut marks: Vec<String> = Vec::new();
    for address in addresses {
        let mut letters = address.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string());
        let free = letters.find(|letter| !marks.contains(letter));
        marks.push(free.unwrap_or_else(|| (marks.len() + 1).to_string()));
    }
    marks
}

/// Where the exchanges with the server are.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    /// Nothing was received yet since the start.
    Starting,
    /// Epoch seconds.
    UpToDate(i64),
    Offline,
    Failed(String),
}

/// The draft of a mail being written.
struct Kept {
    /// The one that was opened, as it was.
    opened: Option<(MailId, Draft)>,
    /// The one it is saved over.
    id: Option<MailId>,
    /// Whether the one opened was written over.
    is_changed: bool,
    /// The app is closing: what was still asked comes too late.
    is_over: bool,
}

impl Kept {
    fn opened(&self) -> Option<&MailId> {
        self.opened.as_ref().map(|(id, _)| id)
    }

    /// The draft to save over in this account.
    fn place(&self, from: u32) -> Option<MailId> {
        [self.id.as_ref(), self.opened()].into_iter().flatten().find(|id| id.account == from).cloned()
    }

    /// It is now in the draft `id`: the one made before, if another, goes.
    fn settle(&mut self, accounts: &Accounts, id: Option<MailId>) {
        self.is_changed |= id.is_some() && id.as_ref() == self.opened();
        let before = std::mem::replace(&mut self.id, id);
        if let Some(before) = before.filter(|before| self.id.as_ref() != Some(before) && self.opened() != Some(before))
        {
            // One draft too many loses nothing.
            let _ = accounts.drop_draft(&before);
        }
    }

    /// The person is done with it: the one opened does not stay behind in
    /// another account.
    fn leave(&self, accounts: &Accounts, from: u32) {
        if let Some(id) = self.opened().filter(|id| id.account != from) {
            let _ = accounts.change(id, Change::Move(Role::Trash));
        }
    }

    fn save(&mut self, accounts: &Accounts, from: u32, draft: Draft) -> Result<MailId, Error> {
        let id = accounts.save_draft(self.place(from).as_ref(), from, draft)?;
        self.settle(accounts, Some(id.clone()));
        Ok(id)
    }

    /// Puts all back as it was before the mail was opened.
    fn forget(&mut self, accounts: &Accounts) -> Result<(), Error> {
        self.settle(accounts, self.opened().cloned());
        if let Some((id, draft)) = self.opened.as_ref().filter(|_| std::mem::take(&mut self.is_changed)) {
            accounts.save_draft(Some(id), id.account, draft.clone())?;
        }
        Ok(())
    }
}

/// A panic while it was held left it as it was.
fn hold(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Writing {
    fn draft(&self) -> Draft {
        let [to, cc, bcc] = [&self.to, &self.cc, &self.bcc].map(Peek::get_untracked);
        let [subject, body] = [&self.subject, &self.body].map(Peek::get_untracked);
        let Draft { answers, instead_of, .. } = self.start.clone();
        let (files, bold) = (self.files.get_untracked(), self.bold.get_untracked());
        Draft { to, cc, bcc, subject, body, answers, instead_of, files, bold }
    }

    /// Whether nothing was written but the signature.
    fn is_blank(&self, draft: &Draft) -> bool {
        let signature = &self.signed.borrow().1.text;
        let is_bare = !signature.is_empty() && draft.body.trim() == signature.trim();
        draft.is_empty() || (is_bare && Draft { body: String::new(), ..draft.clone() }.is_empty())
    }

    /// The mail leaves from another address, which has its own signature, or that
    /// of its address was changed.
    pub fn sign_again(&self, pen: &Pen, from: u32, signature: Signature) {
        let (before, old) = self.signed.borrow().clone();
        if before != from || old != signature {
            pen.change(|page| signing::resigned(page, &old, &signature));
            self.signed.replace((from, signature));
        }
    }

    /// What is not saved yet, to do so while it is written.
    fn unsaved(&self) -> Option<(u32, Draft)> {
        let (from, draft) = (self.from.get_untracked(), self.draft());
        let (account, saved) = &*self.saved.borrow();
        let moved = account.is_some_and(|account| account != from);
        (!self.leaving.get() && !self.is_blank(&draft) && (moved || draft != *saved)).then_some((from, draft))
    }

    /// What is to be kept of it, if anything was typed.
    fn changed(&self) -> Option<Draft> {
        let draft = self.draft();
        let moved = self.id.as_ref().is_some_and(|id| id.account != self.from.get_untracked());
        ((moved || draft != self.start) && !self.is_blank(&draft)).then_some(draft)
    }

    /// Where typing starts in the text: above the mail answered, after the
    /// draft continued.
    pub fn caret(&self) -> usize {
        if self.id.is_some() { signing::caret(&self.start.body, &self.signed.borrow().1) } else { 0 }
    }

    /// An answer leaves from the address that has the mail.
    pub fn is_answer(&self) -> bool {
        self.start.answers.is_some()
    }

    /// Who wrote the mail answered, when they ask that the answer go elsewhere.
    pub fn instead_of(&self) -> Option<&str> {
        self.start.instead_of.as_deref()
    }

    /// Whether the recipient is known, and the text is what is to be typed.
    pub fn is_addressed(&self) -> bool {
        !self.start.to.is_empty()
    }
}

/// The one being written, equal to itself alone.
#[derive(Clone)]
pub struct Shown(pub Rc<Writing>);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The app was asked to close, and mails are still to leave.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    /// It closes once they have left.
    Sending,
    /// They could not: the person says what to do.
    Stuck,
}

pub struct Shared {
    accounts: Arc<Accounts>,
    /// One worker: what is asked is done in order.
    worker: BackgroundPool,
    pub runtime: Runtime,
    pub tasks: Tasks,
    pub lines: Vec<Rc<Line>>,
    pub layout: Layout,
    pub preferences: Rc<Preferences>,

    /// Those of each account, by its number.
    pub folders: Signal<Vec<(u32, Vec<Folder>)>>,
    /// The one chosen in the sidebar.
    pub place: Signal<Place>,
    /// The account chosen under it, or all of them.
    pub only: Signal<Option<u32>>,
    /// The places shown before, for the "back" button of a mouse.
    trail: Rc<RefCell<Vec<Shelf>>>,
    pub query: Signal<String>,
    pub unread_only: Signal<bool>,
    pub items: Signal<Vec<Arc<Summary>>>,
    /// The conversations among them, see [`Look::threads`].
    pub threads: Signal<HashMap<MailId, Arc<Thread>>>,
    /// Where each section of a search begins among them.
    pub sections: Signal<Vec<(usize, Found)>>,
    /// The search they answer: the one typed may be further on.
    pub sought: RefCell<Arc<Search>>,
    /// The lines that wait for the part of their mail that was found.
    passages: RefCell<Vec<Awaited>>,
    /// Those of the addresses to suggest, read as a mail is begun.
    pub people: Signal<Vec<Person>>,
    pub loaded: Signal<bool>,
    pub offset: Signal<f32>,
    /// Answers to an earlier question are dropped.
    turn: Arc<AtomicU64>,

    pub selected: Signal<Option<MailId>>,
    /// The last one closed to come back to the list.
    left: Rc<RefCell<Option<MailId>>>,
    /// Whether a press of Escape is being answered.
    escaping: Rc<Cell<bool>>,
    /// Those chosen together. The one open stays.
    pub marked: Signal<HashSet<MailId>>,
    /// Too many to move without asking.
    pub crowd: Signal<Option<Moving>>,
    /// The last one pressed: those up to another are taken from it.
    anchor: RefCell<Option<MailId>>,
    /// What is read of it, with the rest of its conversation.
    pub opened: Signal<Option<Rc<Opened>>>,
    /// How many mails came in it since.
    pub fresh: Signal<usize>,
    /// An earlier reading is dropped.
    reading: Cell<u64>,
    /// Where they show, when one has a page.
    pub sheet: Sheet,
    /// Where a link leads that says something else, until it is told whether
    /// to go there.
    pub doubt: Signal<Option<String>>,
    /// An image that came with a mail, seen large: its name, and itself.
    pub picture: Signal<Option<(String, Arc<ImageData>)>>,
    pub writing: Signal<Option<Shown>>,
    pub settings: Signal<Option<Settings>>,
    /// Whether the mails are blurred, behind the settings.
    pub blurred: Signal<bool>,
    /// The mails that agents ask to send.
    pub requests: Signal<Vec<Request>>,
    /// The one shown to the person, as it is then.
    pub request: Signal<Option<Request>>,
    /// Whether the search field has the keyboard.
    pub searching: Cell<bool>,
    pub toasts: Toasts,

    /// Another one takes its place, with other accounts: nothing more is asked
    /// here.
    closed: Cell<bool>,
    exits: Exits,

    /// The latest changes, with a number for a message to take back its own,
    /// and whether the mail was open then: it opens again with it.
    undos: RefCell<Vec<(u64, Vec<Before>, bool)>>,
    changes: Cell<u64>,
    /// Those about to leave, the latest last.
    sending: RefCell<Vec<Held>>,
    /// How many are being given to the accounts, to leave.
    handing: Cell<usize>,
    pub closing: Signal<Option<Closing>>,
    /// Closes the app for good.
    end: RefCell<Option<Rc<dyn Fn()>>>,

    pub list: RefCell<Option<NodeHandle>>,
    /// The first mail of each part of the list: a title is above it.
    pub titles: RefCell<Vec<usize>>,
    pub search: RefCell<Option<NodeHandle>>,
    /// What a mail is written in.
    pub pane: RefCell<Option<NodeHandle>>,
    pub clipboard: RefCell<Option<Rc<PlatformService>>>,
}

#[derive(Clone)]
pub struct App(Rc<Shared>);

impl Deref for App {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl App {
    pub fn new(
        accounts: Accounts,
        layout: Layout,
        preferences: Rc<Preferences>,
        r: &Runtime,
        tasks: &Tasks,
        exits: Exits,
    ) -> Result<Self, String> {
        let owners = accounts.owners();
        let marks = marks(&owners.iter().map(|(_, owner)| &*owner.address).collect::<Vec<_>>());
        let services: Vec<_> = owners.iter().map(|(number, _)| accounts.service(*number)).collect();
        let line = |((number, owner), mark)| {
            let service = accounts.service(number);
            Ok(Rc::new(Line {
                number,
                owner,
                service,
                mark,
                alone: service.is_some() && services.iter().filter(|one| **one == service).count() == 1,
                courier: BackgroundPool::new(1, 4)?,
                link: r.signal(Link::Starting),
                exchanging: r.signal(false),
                waiting: r.signal(0),
                held: Cell::new(0),
                blocked: Cell::new(false),
                next: Cell::new(None),
                telling: Cell::new(false),
                goes_on: Cell::new(false),
                since: r.signal(None),
                rests: Cell::new(None),
                asked: Cell::new(None),
                arrivals: Arc::default(),
            }))
        };
        let lines: std::io::Result<Vec<_>> = owners.into_iter().zip(marks).map(line).collect();
        let app = Self(Rc::new(Shared {
            lines: lines.map_err(|error| error.to_string())?,
            layout,
            preferences,
            worker: BackgroundPool::new(1, 256).map_err(|error| error.to_string())?,
            runtime: r.clone(),
            tasks: tasks.clone(),
            folders: r.signal(Vec::new()),
            place: r.signal(Place::Folder(Role::Inbox)),
            only: r.signal(None),
            query: r.signal(String::new()),
            unread_only: r.signal(false),
            items: r.signal(Vec::new()),
            threads: r.signal(HashMap::new()),
            sections: r.signal(Vec::new()),
            sought: RefCell::default(),
            passages: RefCell::default(),
            people: r.signal(Vec::new()),
            loaded: r.signal(false),
            offset: r.signal(0.),
            turn: Arc::default(),
            selected: r.signal(None),
            escaping: Rc::default(),
            marked: r.signal(HashSet::new()),
            crowd: r.signal(None),
            anchor: RefCell::default(),
            left: Rc::default(),
            trail: Rc::default(),
            opened: r.signal(None),
            fresh: r.signal(0),
            reading: Cell::new(0),
            sheet: Sheet::new(r, tasks),
            doubt: r.signal(None),
            picture: r.signal(None),
            writing: r.signal(None),
            searching: Cell::new(false),
            settings: r.signal(None),
            blurred: r.signal(false),
            requests: r.signal(accounts.requests()),
            request: r.signal(None),
            toasts: Toasts::new(r),
            closed: Cell::new(false),
            exits,
            undos: RefCell::default(),
            changes: Cell::new(0),
            sending: RefCell::default(),
            handing: Cell::new(0),
            closing: r.signal(None),
            end: RefCell::default(),
            list: RefCell::default(),
            titles: RefCell::default(),
            search: RefCell::default(),
            pane: RefCell::default(),
            clipboard: RefCell::default(),
            accounts: Arc::new(accounts),
        }));
        let weak = Rc::downgrade(&app.0);
        app.sheet.hear(move |link| {
            if let Some(shared) = weak.upgrade() {
                App(shared).follow(link);
            }
        });
        app.refresh();
        app.keep_up_to_date();
        app.keep_what_is_written();
        Ok(app)
    }

    // ------------------------------------------------------------- working --

    /// Asks the accounts on the worker thread, then tells `then` on this one.
    /// An error shows as a message.
    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Accounts) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, T) + 'static,
    ) {
        self.ask_or(work, then, |app, error| app.fail(error));
    }

    /// As `ask`, with `otherwise` hearing the error.
    fn ask_or<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Accounts) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, T) + 'static,
        otherwise: impl FnOnce(&App, Error) + 'static,
    ) {
        self.ask_on(&self.worker, work, move |app, answer| match answer {
            Ok(value) => then(app, value),
            Err(error) => otherwise(app, error),
        });
    }

    fn ask_on<T: Send + 'static>(
        &self,
        pool: &BackgroundPool,
        work: impl FnOnce(&Accounts) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, Result<T, Error>) + 'static,
    ) {
        if self.closed.get() {
            return;
        }
        let (app, accounts) = (self.clone(), self.accounts.clone());
        let job = pool.spawn(move || work(&accounts));
        self.tasks.spawn(async move {
            let answer = match job {
                Ok(job) => job.await.unwrap_or_else(|_| Err(Error::Storage("Erreur inattendue.".into()))),
                Err(_) => Err(Error::Storage("Trop de demandes à la fois.".into())),
            };
            if !app.closed.get() {
                then(&app, answer);
            }
        });
    }

    fn fail(&self, error: Error) {
        self.toast(Kind::Failed, FAILED, Some(error.to_string()), None);
    }

    /// Says that an account is not whole here.
    pub fn missing(&self, why: String) {
        self.toast(Kind::Failed, "Un compte a un problème", Some(why), None);
    }

    /// Says that the drafts of an address could not be read, and are aside.
    pub fn lost_drafts(&self, address: &str, name: &str) {
        let about = format!(
            "Le fichier des brouillons de {address} était abîmé. Il est gardé à part, sous le nom {name}, et la liste \
             repart de zéro."
        );
        self.toast_for(
            Duration::from_secs(30),
            Kind::Failed,
            "Tes brouillons n'ont pas pu être lus",
            Some(about),
            None,
        );
    }

    fn toast(&self, kind: Kind, title: &str, about: Option<String>, undo: Option<Rc<dyn Fn()>>) {
        let stays = Duration::from_secs(if kind == Kind::Failed { 10 } else { 5 });
        self.toast_for(stays, kind, title, about, undo);
    }

    fn toast_for(
        &self,
        stays: Duration,
        kind: Kind,
        title: &str,
        about: Option<String>,
        undo: Option<Rc<dyn Fn()>>,
    ) -> u64 {
        self.toasts.show(self, Toast { kind, title: title.to_owned(), about, undo, stays })
    }

    fn tell(&self, message: &str) {
        self.toast(Kind::Done, message, None, None);
    }

    // ----------------------------------------------------------- exchanges --

    /// Asks the server for what is new, from now on.
    fn keep_up_to_date(&self) {
        let app = self.clone();
        self.tasks.spawn(async move {
            while !app.closed.get() {
                for line in &app.lines {
                    if line.rests.get().is_none_or(|end| end <= Instant::now()) && app.is_due(line) {
                        app.exchange_of(line, true);
                    }
                }
                zgx::timer::sleep(ASK_EVERY).await;
            }
        });
        let app = self.clone();
        self.tasks.spawn(async move {
            while !app.closed.get() {
                for line in &app.lines {
                    if app.accounts.of(line.number).is_ok_and(|mailbox| mailbox.is_wanted()) {
                        app.exchange_of(line, true);
                    }
                }
                app.requests.set(app.accounts.requests());
                zgx::timer::sleep(HEAR_EVERY).await;
            }
        });
    }

    /// Whether new mails are to be asked for, though the server told of none.
    fn is_due(&self, line: &Line) -> bool {
        let listens = self.accounts.of(line.number).is_ok_and(|mailbox| mailbox.is_listening());
        // What the server did not take is tried again soon.
        let is_calm = matches!(line.link.get_untracked(), Link::UpToDate(_))
            && line.waiting.get_untracked() == 0
            && line.held.get() == 0;
        // Asked at the end of a turn, it is not to skip the one that is due.
        let late = ASK_LISTENING - ASK_EVERY / 2;
        !(listens && is_calm) || line.asked.get().is_none_or(|asked| asked.elapsed() >= late)
    }

    /// Sends what waits, and with `whole` brings the rest up to date. The
    /// accounts do not wait for one another.
    pub fn exchange(&self, whole: bool) {
        for line in &self.lines {
            self.exchange_of(line, whole);
        }
    }

    fn exchange_of(&self, line: &Rc<Line>, whole: bool) {
        if line.exchanging.get_untracked() {
            line.next.set(Some(whole || line.next.get() == Some(true)));
            return;
        }
        line.exchanging.set(true);
        if whole {
            line.asked.set(Some(Instant::now()));
        }
        if line.link.get_untracked() == Link::Starting {
            self.show_arrivals(line);
        }
        let (number, line, start) = (line.number, line.clone(), Instant::now());
        let arrivals = line.arrivals.clone();
        self.ask_on(
            &line.clone().courier,
            move |accounts| {
                arrivals.look(accounts, number, clock::now());
                let exchange = accounts.of(number)?.exchange(whole)?;
                let arrived = if whole { arrivals.take(accounts, number, clock::now()) } else { Vec::new() };
                Ok((exchange, arrivals::notices(accounts, &arrived)))
            },
            move |app, answer| {
                let answer = answer.map(|(exchange, notices)| {
                    app.tell_of(notices);
                    exchange
                });
                line.exchanging.set(false);
                let took = start.elapsed();
                let long = answer.is_ok() && took * REST > ASK_EVERY;
                line.rests.set(long.then(|| Instant::now() + (took * REST).min(REST_MOST)));
                if whole {
                    line.goes_on.set(answer.as_ref().is_ok_and(|exchange| exchange.goes_on));
                }
                app.exchanged(&line, answer, whole);
                app.refresh();
                if let Some(whole) = line.next.take().or_else(|| line.goes_on.get().then_some(true)) {
                    app.exchange_of(&line, whole);
                }
            },
        );
    }

    /// Has Windows tell of the mails that arrived.
    fn tell_of(&self, notices: Vec<Notice>) {
        let notify = self.preferences.notify.borrow().clone();
        if let Some(notify) = notify.filter(|_| !notices.is_empty() && self.preferences.notices.get_untracked()) {
            notify(notices);
        }
    }

    /// Shows what a notification was about: its mail, or the inbox.
    pub fn show_told(&self, tag: &str) {
        // What is over the mails would hide it.
        self.settings.set(None);
        self.doubt.set(None);
        self.picture.set(None);
        self.crowd.set(None);
        self.request.set(None);
        self.stop_writing();
        self.go(Place::Folder(Role::Inbox), None);
        if let Some(id) = arrivals::told(tag) {
            self.open(&id);
        }
    }

    /// Says why Windows shows none.
    pub fn not_told(&self, why: &str) {
        self.toast(Kind::Failed, "Windows ne montre pas les notifications", Some(why.to_owned()), None);
    }

    pub fn line(&self, number: u32) -> Option<&Rc<Line>> {
        self.lines.iter().find(|line| line.number == number)
    }

    /// The address of the mailbox that has this mail.
    pub fn address_of(&self, mail: &MailId) -> &str {
        self.line(mail.account).map_or("", |line| &line.owner.address)
    }

    /// Whether the account of a mail has to be told.
    pub fn several(&self) -> bool {
        self.lines.len() > 1
    }

    /// Shows what the first exchange brings while it goes on.
    fn show_arrivals(&self, line: &Rc<Line>) {
        let (app, line) = (self.clone(), line.clone());
        self.tasks.spawn(async move {
            loop {
                zgx::timer::sleep(SHOW_EVERY).await;
                if !line.exchanging.get_untracked() || app.closed.get() {
                    return;
                }
                app.refresh();
            }
        });
    }

    fn exchanged(&self, line: &Line, answer: Result<Exchange, Error>, whole: bool) {
        // Said of the account, when there are several.
        let told = |about: String| match self.several() {
            true => Some(format!("{} : {about}", line.owner.address)),
            false => Some(about),
        };
        let Exchange { sent, waiting, refused, held, blocked, .. } = match answer {
            Ok(exchange) => {
                if whole {
                    line.since.set(exchange.since);
                    line.link.set(Link::UpToDate(clock::now()));
                }
                exchange
            }
            Err(Error::Offline) => {
                line.link.set(Link::Offline);
                return;
            }
            Err(error) => {
                let link = Link::Failed(error.to_string());
                // Said once, then in the sidebar for as long as it lasts.
                if line.link.with_untracked(|now| *now != link) {
                    self.toast(Kind::Failed, "Les mails n'arrivent plus", told(error.to_string()), None);
                }
                line.link.set(link);
                return;
            }
        };
        line.waiting.set(waiting);
        // Each whole exchange counts them again: said when there are more.
        if whole && held > line.held.replace(held) {
            let about = "Ce que tu viens de changer se voit ici, mais pas encore dans ta boîte mail.".to_owned();
            self.toast(Kind::Failed, "La boîte mail n'a pas suivi", told(about), None);
        }
        match sent {
            0 => {}
            1 => self.tell("Mail envoyé"),
            _ => self.tell(&format!("{sent} mails envoyés")),
        }
        // Said on connecting, and again for each mail that stays.
        if blocked && !line.blocked.replace(true) && refused.is_empty() {
            let about = format!("{BLOCKED} Recevoir, lire et ranger marchent.");
            self.toast(Kind::Failed, "Tu ne peux pas encore envoyer d'ici", told(about), None);
        }
        if !refused.is_empty() {
            // Closing would hide it.
            self.stay();
        }
        for subject in refused {
            let why = if blocked {
                BLOCKED
            } else {
                "Vérifie l'adresse, et les pièces jointes : Gmail refuse les programmes."
            };
            let about = format!("{why} « {subject} » est de nouveau dans les brouillons.");
            self.toast(Kind::Failed, "Un mail n'est pas parti", told(about), None);
        }
    }

    /// Tells the server of this account soon about a change made here.
    fn tell_server(&self, account: u32) {
        let Some(line) = self.line(account).filter(|line| !line.telling.replace(true)).cloned() else { return };
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(TELL_AFTER).await;
            line.telling.set(false);
            app.exchange_of(&line, true);
        });
    }

    /// Tells those of these mails.
    fn tell_servers(&self, ids: &[MailId]) {
        for account in ids.iter().map(|id| id.account).collect::<BTreeSet<_>>() {
            self.tell_server(account);
        }
    }

    /// Opens the settings, once the mail behind them can be blurred like the rest.
    pub fn open_settings(&self, part: Settings) {
        let settings = self.settings.clone();
        self.sheet.cover(move || {
            settings.set(Some(part));
        });
    }

    /// Closes the settings, to leave these mails for a while or for good.
    fn step_out(&self) {
        self.settings.set(None);
        self.stop_writing();
    }

    /// Goes to the connection of one more account.
    pub fn add_account(&self, service: Service) {
        self.step_out();
        (self.exits.add)(service);
    }

    /// Asks for the access to an account again. Everything stays here.
    pub fn sign_in(&self, account: u32) {
        self.step_out();
        (self.exits.sign_in)(account);
    }

    /// Takes an account and its mails off this computer.
    pub fn leave(&self, account: u32) {
        self.step_out();
        (self.exits.leave)(account);
    }

    /// What erasing everything would lose: nowhere but here.
    pub fn only_here(&self) -> OnlyHere {
        let drafts = self.folders.with(|all| {
            let folders = all.iter().flat_map(|(_, folders)| folders);
            folders.filter(|folder| folder.role == Role::Drafts).map(|folder| folder.total).sum()
        });
        let waiting: usize = self.lines.iter().map(|line| line.waiting.get()).sum();
        OnlyHere { drafts, unsent: waiting + self.sending.borrow().len(), writing: self.writing.with(Option::is_some) }
    }

    /// Takes everything off this computer. What waits does not leave.
    pub fn erase(&self) {
        self.settings.set(None);
        self.sending.take();
        self.leave_writing();
        self.closed.set(true);
        (self.exits.erase)();
    }

    /// Asks nothing more: another one takes its place.
    pub fn stop(&self) {
        self.let_go();
        self.closed.set(true);
    }

    /// Whether nothing was received yet from an account since the start.
    pub fn starting(&self) -> bool {
        self.lines.iter().any(|line| line.link.get() == Link::Starting)
    }

    // ---------------------------------------------------------------- list --

    /// Where the list is from: a search looks everywhere.
    pub fn listed(&self) -> Place {
        if self.query.with(|query| query.trim().is_empty()) { self.place.get() } else { Place::Everywhere }
    }

    /// Reads the list and the counts again. What is shown stays meanwhile.
    pub fn refresh(&self) {
        let turn = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let latest = self.turn.clone();
        let (only, query) = self.runtime.untracked(|| {
            let place = self.listed();
            let query = Query {
                place,
                search: Some(self.query.get()).filter(|text| !text.trim().is_empty()).map(|text| Search::new(&text)),
                unread_only: self.unread_only.get(),
                keep: self.selected.get(),
                blocked: Arc::default(),
            };
            (if place == Place::Everywhere { None } else { self.only.get() }, query)
        });
        let sought = Arc::new(query.search.clone().unwrap_or_default());
        self.ask(
            // Typed further meanwhile: only the last question is answered.
            move |accounts| Ok((latest.load(Ordering::Relaxed) == turn).then(|| accounts.look(only, query))),
            move |app, look| {
                let look = look.filter(|_| app.turn.load(Ordering::Relaxed) == turn);
                if let Some(Look { folders, items, threads, sections, problem }) = look {
                    app.sought.replace(sought);
                    app.runtime.batch(|| {
                        app.folders.set(folders);
                        app.sections.set(sections);
                        app.threads.set(threads);
                        app.items.set(items);
                        app.follow_open();
                        app.unmark_missing();
                        app.loaded.set(true);
                    });
                    if let Some(error) = problem {
                        app.fail(error);
                    }
                }
            },
        );
    }

    /// Reads the part of a mail where this search was found, for a line that
    /// shows. Those of the lines made at the same time are read together.
    pub fn seek_passage(&self, id: &MailId, search: &Arc<Search>, shown: &Signal<Option<String>>) {
        let is_first = {
            let mut waiting = self.passages.borrow_mut();
            waiting.push((id.clone(), search.clone(), shown.clone()));
            waiting.len() == 1
        };
        if is_first {
            let app = self.clone();
            self.tasks.spawn(async move { app.seek_passages() });
        }
    }

    fn seek_passages(&self) {
        let waiting = self.passages.take();
        // The lines of an earlier search are gone.
        let sought = self.sought.borrow().clone();
        let waiting: Vec<_> = waiting.into_iter().filter(|(_, search, _)| *search == sought).collect();
        if waiting.is_empty() {
            return;
        }
        let ids: Vec<_> = waiting.iter().map(|(id, ..)| id.clone()).collect();
        let (latest, turn) = (self.turn.clone(), self.turn.load(Ordering::Relaxed));
        self.ask(
            move |accounts| {
                let mut parts = Vec::new();
                for id in &ids {
                    // A new question goes first, and what is left comes after.
                    if !parts.is_empty() && latest.load(Ordering::Relaxed) != turn {
                        break;
                    }
                    parts.push(accounts.passage(id, &sought).ok().flatten().unwrap_or_default());
                }
                Ok(parts)
            },
            move |app, parts| {
                let mut waiting = waiting.into_iter();
                app.runtime.batch(|| {
                    for (part, (_, _, shown)) in parts.into_iter().zip(waiting.by_ref()) {
                        shown.set(Some(part));
                    }
                });
                for (id, search, shown) in waiting {
                    app.seek_passage(&id, &search, &shown);
                }
            },
        );
    }

    /// Opens a place, for all the accounts or `only` one.
    pub fn go(&self, place: Place, only: Option<u32>) {
        let before = (self.place.get_untracked(), self.only.get_untracked());
        if before != (place, only) {
            let mut trail = self.trail.borrow_mut();
            if trail.len() == TRAIL_MAX {
                trail.remove(0);
            }
            trail.push(before);
        }
        self.show_place(place, only);
    }

    fn show_place(&self, place: Place, only: Option<u32>) {
        self.layout.visit(place);
        self.query.set(String::new());
        self.unread_only.set(false);
        self.place.set(place);
        self.only.set(only);
        self.close();
        self.relist();
    }

    /// Leaves what is in front: a dialog, the mail being written, the mails
    /// chosen, the mail open, then the search. Whether there was one.
    pub fn go_back(&self) -> bool {
        if self.crowd.set(None) || self.picture.set(None) || self.doubt.set(None) || self.settings.set(None) {
            return true;
        }
        if self.writing.with_untracked(Option::is_some) {
            self.stop_writing();
        } else if self.is_marking() {
            self.unmark();
        } else if self.selected.with_untracked(Option::is_some) {
            *self.left.borrow_mut() = self.selected.get_untracked();
            self.close();
        } else if !self.query.with_untracked(String::is_empty) {
            self.clear_search();
        } else {
            return false;
        }
        true
    }

    /// The same, for the Escape key. Once a page was clicked, zgx says each press
    /// twice: to the page's own binding, and to the window.
    pub fn escape(&self) -> bool {
        if self.escaping.replace(true) {
            return true;
        }
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(ONE_PRESS).await;
            app.escaping.set(false);
        });
        self.go_back()
    }

    /// The same, then the place shown before: the "back" button of a mouse.
    pub fn go_further_back(&self) {
        if self.go_back() {
            return;
        }
        let before = self.trail.borrow_mut().pop();
        if let Some((place, only)) = before {
            self.show_place(place, only);
        }
    }

    /// The question changed: its answer is read from the top.
    pub fn relist(&self) {
        self.unmark();
        self.offset.set(0.);
        self.refresh();
    }

    /// Lists the mails of an address, those sent to it too.
    pub fn search_for(&self, address: &str) {
        self.query.set(address.to_owned());
    }

    /// Receives the mails of this period, and no older one.
    pub fn receive_since(&self, period: Period) {
        self.kept(self.preferences.receive_since(period));
        self.exchange(true);
    }

    /// Says that a setting could not be kept.
    pub fn kept(&self, outcome: Result<(), String>) {
        if let Err(why) = outcome {
            self.toast(Kind::Failed, "Le réglage n'a pas été gardé", Some(why), None);
        }
    }

    pub fn copy(&self, address: &str) {
        let copied =
            self.clipboard.borrow().as_ref().is_some_and(|platform| platform.0.set_clipboard_text(address.into()));
        self.toast(
            if copied { Kind::Done } else { Kind::Failed },
            if copied { "Adresse copiée" } else { "L'adresse n'a pas pu être copiée" },
            Some(address.to_owned()),
            None,
        );
    }

    pub fn clear_search(&self) {
        self.query.set(String::new());
        self.relist();
        self.leave_search();
    }

    pub fn leave_search(&self) {
        if let Some(field) = &*self.search.borrow() {
            field.blur();
        }
    }

    // ----------------------------------------------------------- open mail --

    fn position(&self) -> Option<usize> {
        self.position_of(&self.selected.get_untracked()?)
    }

    fn position_of(&self, id: &MailId) -> Option<usize> {
        let line = |id: &MailId| self.items.with_untracked(|items| items.iter().position(|item| item.id == *id));
        // Or the line of its conversation.
        line(id).or_else(|| {
            let is_in = |thread: &Thread| thread.here.iter().any(|mail| mail.id == *id);
            line(&self.threads.with_untracked(|all| all.iter().find(|(_, one)| is_in(one)).map(|(id, _)| id.clone()))?)
        })
    }

    /// How many mails the list has, those of its conversations too.
    pub fn count_listed(&self) -> usize {
        let lines = self.items.with(Vec::len);
        lines + self.threads.with(|threads| threads.values().map(|thread| thread.here.len() - 1).sum::<usize>())
    }

    pub fn thread_of(&self, id: &MailId) -> Option<Arc<Thread>> {
        self.threads.with_untracked(|threads| threads.get(id).cloned())
    }

    /// The mails that lines of the list stand for: of a conversation, all those
    /// of the folder.
    pub fn whole(&self, lines: &[Arc<Summary>]) -> Vec<Arc<Summary>> {
        self.threads.with_untracked(|threads| {
            let of =
                |line: &Arc<Summary>| threads.get(&line.id).map_or_else(|| vec![line.clone()], |one| one.here.clone());
            lines.iter().flat_map(of).collect()
        })
    }

    fn is_open(&self, id: &MailId) -> bool {
        self.selected.with_untracked(|now| now.as_ref() == Some(id))
    }

    /// The mail open, as the list has it.
    pub fn current(&self) -> Option<Arc<Summary>> {
        let id = self.selected.get()?;
        self.items.with(|items| items.iter().find(|item| item.id == id).cloned())
    }

    fn close(&self) {
        self.reading.update(|turn| turn + 1);
        self.selected.set(None);
        self.opened.set(None);
        self.fresh.set(0);
    }

    /// The list changed: the line of the mail open may be another one, and its
    /// conversation have more mails.
    fn follow_open(&self) {
        let Some(at) = self.position() else { return };
        let Some(id) = self.items.with_untracked(|items| items.get(at).map(|line| line.id.clone())) else { return };
        self.selected.set(Some(id.clone()));
        let (Some(opened), Some(thread)) = (self.opened.get_untracked(), self.thread_of(&id)) else { return };
        // Another one is on its way to the screen.
        if !thread.all.iter().any(|mail| opened.has(&mail.id)) {
            return;
        }
        let more = thread.all.len().saturating_sub(opened.count());
        let is_answered = thread
            .all
            .last()
            .is_some_and(|mail| reply::is_sent(mail.folder, &mail.from.address, self.address_of(&mail.id)));
        // One the person just sent takes its place. Another would push away
        // what is being read: it is told.
        if more > 0 && is_answered {
            self.read(conversation::MOST, None);
        } else {
            self.fresh.set(more);
        }
    }

    pub fn open(&self, id: &MailId) {
        self.unmark();
        // A mail of a conversation opens it.
        let line =
            self.position_of(id).and_then(|at| self.items.with_untracked(|items| Some(items.get(at)?.id.clone())));
        let id = line.unwrap_or_else(|| id.clone());
        *self.anchor.borrow_mut() = Some(id.clone());
        if self.selected.set(Some(id)) {
            self.read(conversation::MOST, None);
        }
    }

    /// Reads the mail open and those of its conversation, no more than the
    /// `most` latest, and begins with `from`. They count as read once they were
    /// shown for a while.
    fn read(&self, most: usize, from: Option<MailId>) {
        let Some(id) = self.selected.get_untracked() else { return };
        self.reading.update(|turn| turn + 1);
        let turn = self.reading.get();
        let folder = match self.runtime.untracked(|| self.listed()) {
            place @ Place::Folder(folder) if place.has_threads() => Some(folder),
            _ => None,
        };
        let own = self.address_of(&id).to_owned();
        let shows = self.preferences.shows_images(&own);
        self.ask(
            move |accounts| conversation::read(accounts, &id, folder, most, &shows),
            move |app, read| {
                if app.reading.get() != turn {
                    return;
                }
                let opened = Opened::new(read, from.as_ref(), &own);
                app.runtime.batch(|| {
                    app.fresh.set(0);
                    app.opened.set(Some(Rc::new(opened)));
                });
                let app = app.clone();
                app.tasks.clone().spawn(async move {
                    zgx::timer::sleep(READ_AFTER).await;
                    if app.reading.get() == turn {
                        app.mark_open_read();
                    }
                });
            },
        );
    }

    fn mark_open_read(&self) {
        let Some(line) = self.runtime.untracked(|| self.current()) else { return };
        let mails = self.thread_of(&line.id).map_or_else(|| vec![line], |thread| thread.all.clone());
        // Not those that came since.
        let shown = self.opened.get_untracked();
        let is_shown = |id: &MailId| shown.as_ref().is_some_and(|opened| opened.has(id));
        let ids: Vec<_> =
            mails.iter().filter(|mail| !mail.seen && is_shown(&mail.id)).map(|mail| mail.id.clone()).collect();
        if !ids.is_empty() {
            self.ask(
                move |accounts| Ok(accounts.change_all(&ids, Change::Seen(true))),
                |app, outcomes| {
                    app.refresh();
                    let done: Vec<_> = outcomes.into_iter().flatten().map(|before| before.id).collect();
                    app.tell_servers(&done);
                },
            );
        }
    }

    /// Shows the images from the internet of the mails open, now and each time
    /// they are opened again.
    pub fn show_images(&self) {
        let Some(opened) = self.opened.get_untracked() else { return };
        let mails = opened.remote_pages().map(|page| page.print.clone()).collect();
        let address = self.address_of(&opened.latest().id);
        // Shown even when that cannot be written.
        self.kept(self.preferences.show_images_of(address, mails));
        self.sheet.show_images(self.images_of(&opened));
    }

    /// Which of the mails open show their images from the internet.
    pub fn images_of(&self, opened: &Opened) -> Vec<bool> {
        opened.images(&self.preferences.shows_images(self.address_of(&opened.latest().id)))
    }

    /// Shows the mails that came in the conversation open.
    pub fn show_fresh(&self) {
        self.read(conversation::MOST, None);
    }

    /// Reads all the mails of the conversation open.
    pub fn show_earlier(&self) {
        // Where they were read from, those before are above.
        let from = self.opened.with_untracked(|opened| opened.as_ref().map(|opened| opened.messages[0].id.clone()));
        self.read(usize::MAX, from);
    }

    /// Opens the mail `by` lines further, the first one when none is open.
    pub fn step(&self, by: isize) {
        let last = match self.items.with_untracked(Vec::len) {
            0 => return,
            count => count - 1,
        };
        // From the mail just closed, if none is open.
        let left = || self.left.borrow().as_ref().and_then(|id| self.position_of(id));
        let from = self.position().or_else(left);
        self.open_at(from.map_or(0, |at| at.saturating_add_signed(by).min(last)));
    }

    pub fn open_at(&self, at: usize) {
        let id = self.items.with_untracked(|items| items.get(at).or(items.last()).map(|item| item.id.clone()));
        let Some(id) = id else { return };
        self.open(&id);
        if let (Some(list), Some(at)) = (&*self.list.borrow(), self.position()) {
            // The very first shows its day too.
            let above = self.titles.borrow().iter().filter(|first| **first <= at).count();
            list.scroll_to_row(if at == 0 { 0 } else { at + above }, RowAlign::Nearest);
        }
    }

    // ----------------------------------------------------- mails together --

    pub fn is_marking(&self) -> bool {
        self.marked.with_untracked(|marked| !marked.is_empty())
    }

    pub fn unmark(&self) {
        if self.is_marking() {
            self.marked.set(HashSet::new());
        }
    }

    /// What is done to them is only done to those that show.
    fn unmark_missing(&self) {
        if !self.is_marking() {
            return;
        }
        let here = self.items.with_untracked(|items| {
            let here = |marked: &HashSet<MailId>| {
                let shown = items.iter().filter(|mail| marked.contains(&mail.id));
                shown.map(|mail| mail.id.clone()).collect::<HashSet<_>>()
            };
            self.marked.with_untracked(here)
        });
        self.marked.set(here);
    }

    /// A mail pressed in the list: with Ctrl it joins those chosen or leaves
    /// them, with Shift all up to it are chosen, else it opens.
    pub fn press(&self, id: &MailId, modifiers: Modifiers) {
        let Modifiers { shift, control, .. } = modifiers;
        if !shift && !control {
            return self.choose(id);
        }
        self.stop_writing();
        let mut marked = self.marked.get_untracked();
        if shift {
            let Some(at) = self.position_of(id) else { return };
            let from = self.anchor.borrow().as_ref().and_then(|anchor| self.position_of(anchor)).unwrap_or(at);
            if !control {
                marked.clear();
            }
            self.items.with_untracked(|items| {
                marked.extend(items[from.min(at)..=from.max(at)].iter().map(|mail| mail.id.clone()));
            });
            if from == at {
                *self.anchor.borrow_mut() = Some(id.clone());
            }
        } else {
            if marked.is_empty() {
                // The one open is the first of them.
                marked.extend(
                    self.selected.get_untracked().filter(|open| open != id && self.position_of(open).is_some()),
                );
                marked.insert(id.clone());
            } else if !marked.remove(id) {
                marked.insert(id.clone());
            }
            *self.anchor.borrow_mut() = Some(id.clone());
        }
        self.marked.set(marked);
    }

    /// Chooses all the mails listed: those of the folder, or found, or not read.
    pub fn mark_all(&self) {
        self.stop_writing();
        self.marked.set(self.items.with_untracked(|items| items.iter().map(|mail| mail.id.clone()).collect()));
    }

    /// The mails chosen together, in the order of the list.
    pub fn chosen(&self) -> Vec<Arc<Summary>> {
        self.marked.with(|marked| {
            if marked.is_empty() {
                return Vec::new();
            }
            self.items.with(|items| items.iter().filter(|mail| marked.contains(&mail.id)).cloned().collect())
        })
    }

    /// Those chosen if this one is among them, else this one.
    pub fn with_it(&self, mail: &Arc<Summary>) -> Vec<Arc<Summary>> {
        match self.marked.with_untracked(|marked| marked.contains(&mail.id)) {
            true => self.runtime.untracked(|| self.chosen()),
            false => vec![mail.clone()],
        }
    }

    /// Does something with the mails chosen, or else with the mail open.
    pub fn with_chosen(&self, act: impl FnOnce(&Self, &[Arc<Summary>])) {
        let mut mails = self.runtime.untracked(|| self.chosen());
        if mails.is_empty() {
            mails.extend(self.runtime.untracked(|| self.current()));
        }
        if !mails.is_empty() {
            act(self, &mails);
        }
    }

    // ------------------------------------------------------------- changes --

    fn count(&self) -> u64 {
        self.changes.set(self.changes.get() + 1);
        self.changes.get()
    }

    /// Remembers what a change can be taken back to.
    fn remember(&self, before: Vec<Before>, was_open: bool) -> u64 {
        let number = self.count();
        let mut undos = self.undos.borrow_mut();
        if undos.len() == UNDO_MAX {
            undos.remove(0);
        }
        undos.push((number, before, was_open));
        number
    }

    /// Takes back the change of this number, unless it already was.
    fn undo(&self, number: u64) {
        let mut undos = self.undos.borrow_mut();
        let Some(at) = undos.iter().position(|(known, ..)| *known == number) else { return };
        let (_, before, was_open) = undos.remove(at);
        drop(undos);
        let ids: Vec<_> = before.iter().map(|before| before.id.clone()).collect();
        self.ask(
            // Those it could take back are, whatever became of the others.
            move |accounts| Ok(accounts.undo_all(&before)),
            move |app, outcome| {
                app.refresh();
                app.tell_servers(&ids);
                if let Err(error) = outcome {
                    return app.fail(error);
                }
                // Gmail may give it back to the inbox, not to the label listed.
                let labelled = matches!(app.place.get_untracked(), Place::Folder(Role::Own(_)));
                if let ([id, ..], true) = (&*ids, was_open && !labelled) {
                    app.open(id);
                }
            },
        );
    }

    pub fn undo_last(&self) {
        let held = self.sending.borrow().last().map(|held| held.number);
        if let Some(number) = held {
            return self.take_back(number);
        }
        let last = self.undos.borrow().last().map(|(number, ..)| *number);
        match last {
            Some(number) => self.undo(number),
            None => self.tell("Rien à annuler"),
        }
    }

    /// Does something with the mail open, if there is one, whatever others are
    /// chosen.
    pub fn with_current(&self, act: impl FnOnce(&Self, &Arc<Summary>)) {
        if let Some(mail) = self.runtime.untracked(|| self.current()) {
            act(self, &mail);
        }
    }

    /// Marks them all as read, or as not read when they all are.
    pub fn toggle_seen(&self, mails: &[Arc<Summary>]) {
        // A draft has nothing to be read.
        let mails: Vec<_> = mails.iter().filter(|mail| mail.folder != Role::Drafts).cloned().collect();
        let seen = mails.iter().any(|mail| !mail.seen);
        // Of a conversation, the latest alone is to be read again.
        let mails = if seen { self.whole(&mails) } else { mails };
        let ids = mails.iter().filter(|mail| mail.seen != seen).map(|mail| mail.id.clone()).collect();
        self.change(ids, Change::Seen(seen), if seen { "marqués comme lus" } else { "marqués comme non lus" });
    }

    /// Follows them all, or no longer when they all are.
    pub fn toggle_star(&self, mails: &[Arc<Summary>]) {
        let starred = mails.iter().any(|mail| !mail.starred);
        // A conversation is followed by its latest mail.
        let mails = if starred { mails.to_vec() } else { self.whole(mails) };
        let ids = mails.iter().filter(|mail| mail.starred != starred).map(|mail| mail.id.clone()).collect();
        self.change(ids, Change::Starred(starred), if starred { "suivis" } else { "ne sont plus suivis" });
    }

    /// Changes mails that stay where they are. Several are said, one shows.
    fn change(&self, ids: Vec<MailId>, change: Change, done: &'static str) {
        if ids.is_empty() {
            return;
        }
        let several = ids.len() > 1;
        self.ask(
            move |accounts| Ok(accounts.change_all(&ids, change)),
            move |app, outcomes| {
                let was_open = matches!(&*outcomes, [Ok(before)] if app.is_open(&before.id));
                let number = app.changed(outcomes, was_open);
                if let Some((number, count)) = number.filter(|_| several) {
                    app.tell_undo(number, format!("{} mails {done}", thousands(count)));
                }
                app.refresh();
            },
        );
    }

    /// Remembers what was changed, and says what could not be. Answers the
    /// number to take it back, and how many it is about.
    fn changed(&self, outcomes: Vec<Result<Before, Error>>, was_open: bool) -> Option<(u64, usize)> {
        let count = outcomes.len();
        let mut problem = None;
        let mut done = Vec::with_capacity(count);
        for outcome in outcomes {
            match outcome {
                Ok(before) => done.push(before),
                Err(error) => problem = problem.or(Some(error)),
            }
        }
        if let Some(error) = problem {
            let title = match (count, count - done.len()) {
                (1, _) => FAILED.to_owned(),
                (_, 1) => "1 mail n'a pas changé".to_owned(),
                (_, failed) => format!("{} mails n'ont pas changé", thousands(failed)),
            };
            self.toast(Kind::Failed, &title, Some(error.to_string()), None);
        }
        if done.is_empty() {
            return None;
        }
        self.tell_servers(&done.iter().map(|before| before.id.clone()).collect::<Vec<_>>());
        let count = done.len();
        Some((self.remember(done, was_open), count))
    }

    fn tell_undo(&self, number: u64, title: String) {
        let undo = {
            let app = self.clone();
            move || app.undo(number)
        };
        self.toast(Kind::Done, &title, None, Some(Rc::new(undo)));
    }

    /// Archives mails, or brings them back to the inbox when they are already
    /// put away.
    pub fn archive(&self, lines: &[Arc<Summary>]) {
        let mails = &*self.whole(lines);
        let of =
            |wanted: fn(Role) -> bool| -> Vec<_> { mails.iter().filter(|mail| wanted(mail.folder)).cloned().collect() };
        let received = of(|role| role == Role::Inbox);
        if !received.is_empty() {
            return self.take(&received, Role::Archive, ["Mail archivé", "archivés"]);
        }
        let away = of(|role| matches!(role, Role::Archive | Role::Trash | Role::Spam));
        if !away.is_empty() {
            return self.take(&away, Role::Inbox, ["Mail remis en réception", "remis en réception"]);
        }
        self.tell(match mails {
            [mail] => match mail.folder {
                Role::Drafts => "Un brouillon ne s'archive pas",
                // Gmail lets no sent mail out but to the trash.
                Role::Sent => "Un mail envoyé ne s'archive pas",
                _ => "Ce mail est déjà rangé dans un dossier",
            },
            _ => "Ces mails ne s'archivent pas",
        });
    }

    pub fn delete(&self, lines: &[Arc<Summary>]) {
        let mails = &*self.whole(lines);
        let kept: Vec<_> = mails.iter().filter(|mail| mail.folder != Role::Trash).cloned().collect();
        match (kept.is_empty(), mails.len()) {
            (false, _) => self.take(&kept, Role::Trash, ["Mail mis à la corbeille", "mis à la corbeille"]),
            (_, 1) => self.tell("Ce mail est déjà dans la corbeille"),
            _ => self.tell("Ces mails sont déjà dans la corbeille"),
        }
    }

    /// Moves mails, once the person is sure when they are many.
    fn take(&self, mails: &[Arc<Summary>], to: Role, done: [&'static str; 2]) {
        let moving = Moving { mails: mails.to_vec(), to, done };
        if mails.len() > MANY {
            self.crowd.set(Some(moving));
        } else {
            self.move_all(&moving);
        }
    }

    /// The person is sure.
    pub fn move_crowd(&self) {
        if let Some(moving) = self.crowd.get_untracked() {
            self.crowd.set(None);
            self.move_all(&moving);
        }
    }

    /// Moves mails. They leave the list at once. When the only one was open the
    /// next one opens: the same key again takes the next mail.
    fn move_all(&self, moving: &Moving) {
        let Moving { mails, to, done: [one, several] } = moving.clone();
        if to == Role::Trash {
            mails.iter().for_each(|mail| self.keep_from_leaving(&mail.id));
        }
        let ids: Vec<_> = mails.iter().map(|mail| mail.id.clone()).collect();
        // A mail, or the conversation of a line.
        let whole = self.thread_of(&ids[0]).map_or(1, |thread| thread.here.len());
        let is_alone = !self.is_marking() && ids.len() == whole;
        let was_open = is_alone && self.is_open(&ids[0]);
        let leaves = to == Role::Trash || matches!(self.runtime.untracked(|| self.listed()), Place::Folder(_));
        if leaves {
            let at = self.position_of(&ids[0]);
            let gone: HashSet<_> = ids.iter().collect();
            // An answer on its way still has them.
            self.turn.fetch_add(1, Ordering::Relaxed);
            self.runtime.batch(|| {
                self.sections.update(|sections| {
                    self.items.with_untracked(|items| {
                        for (start, _) in sections {
                            *start -= items[..*start].iter().filter(|mail| gone.contains(&mail.id)).count();
                        }
                    });
                });
                self.threads.update(|threads| threads.retain(|line, _| !gone.contains(line)));
                self.items.update(|items| items.retain(|mail| !gone.contains(&mail.id)));
                self.unmark_missing();
                match at {
                    Some(at) if was_open && !self.items.with_untracked(Vec::is_empty) => self.open_at(at),
                    // Open behind those chosen, or the last of the list.
                    _ if ids.iter().any(|id| self.is_open(id)) => self.close(),
                    _ => {}
                }
            });
        }
        self.ask(
            move |accounts| Ok(accounts.change_all(&ids, Change::Move(to))),
            move |app, outcomes| {
                if let Some((number, count)) = app.changed(outcomes, was_open) {
                    app.tell_undo(
                        number,
                        match count {
                            1 => one.to_owned(),
                            _ => format!("{} mails {several}", thousands(count)),
                        },
                    );
                }
                // One that could not leave comes back.
                app.refresh();
            },
        );
    }

    /// Keeps the sender of a mail out of the inbox, or no longer when the
    /// blocked mails are listed.
    pub fn block(&self, mail: &Arc<Summary>) {
        if mail.folder != Role::Inbox {
            return self.tell("On bloque un expéditeur depuis la boîte de réception");
        }
        let on = self.runtime.untracked(|| self.listed()) != Place::Blocked;
        self.set_blocked(mail.from.address.clone(), on);
    }

    fn set_blocked(&self, address: String, on: bool) {
        let asked = address.clone();
        self.ask(
            move |accounts| accounts.block(&asked, on),
            move |app, ()| {
                let shown = app.runtime.untracked(|| app.current());
                if shown.is_some_and(|mail| mail.from.address.eq_ignore_ascii_case(&address)) {
                    app.close();
                }
                app.refresh();
                let (title, about) = match on {
                    true => ("Expéditeur bloqué", format!("Les mails de {address} vont dans « Bloqué ».")),
                    false => ("Expéditeur débloqué", format!("Les mails de {address} reviennent en réception.")),
                };
                let undo = with!([app] move || app.set_blocked(address.clone(), !on));
                app.toast(Kind::Done, title, Some(about), Some(Rc::new(undo)));
            },
        );
    }

    /// The folders of its own that this account has.
    pub fn own_folders(&self, account: u32) -> Vec<&'static str> {
        self.folders.with(|all| {
            let folders = all.iter().filter(|(number, _)| *number == account).flat_map(|(_, folders)| folders);
            folders.filter_map(|folder| if let Role::Own(name) = folder.role { Some(name) } else { None }).collect()
        })
    }

    /// Whether an account, or this one, has the folder.
    pub fn has(&self, role: Role, account: Option<u32>) -> bool {
        self.folders.with(|all| {
            let mut asked = all.iter().filter(|(number, _)| account.is_none_or(|account| account == *number));
            asked.any(|(_, folders)| folders.iter().any(|folder| folder.role == role))
        })
    }

    // --------------------------------------------------- links and files --

    /// Goes where a link of a mail leads.
    fn follow(&self, link: Target) {
        match link {
            Target::Site(address) => self.browse(address),
            Target::Lying(address) => {
                self.doubt.set(Some(address));
            }
            Target::Mail(to) => self.write_with(Draft { to, ..Default::default() }),
            Target::Earlier => self.show_earlier(),
            Target::Answer(at) => {
                if let Some(message) = self.shown(at) {
                    self.answer_to(&message);
                }
            }
            Target::AnswerAll(at) => {
                if let Some(message) = self.shown(at) {
                    self.answer_all_to(&message);
                }
            }
            Target::Forward(at) => {
                if let Some(message) = self.shown(at) {
                    self.forward_on(&message);
                }
            }
            Target::File { mail, file, save } => {
                let Some(message) = self.shown(mail) else { return };
                let Some(name) = message.attachments.get(file).map(|file| files::safe_name(&file.name)) else { return };
                match save {
                    true => self.ask_where_to_save(&message.id, file, name),
                    false => self.open_file(&message.id, file, name),
                }
            }
        }
    }

    /// The mail at this place of the conversation open.
    fn shown(&self, at: usize) -> Option<Rc<Message>> {
        self.opened.with_untracked(|opened| opened.as_ref()?.messages.get(at).cloned())
    }

    /// Opens a site in the person's own browser.
    pub fn browse(&self, address: String) {
        // As a browser reads it, with nothing for Windows to understand otherwise.
        let Some(address) = mail_store::web_address(&address) else {
            return self.fail(Error::Refused("Ce lien ne mène à aucun site.".into()));
        };
        self.ask(
            // No command line: an address is whatever a stranger wrote.
            move |_| open::that_detached(address).map_err(|_| Error::Refused("Le navigateur ne s'ouvre pas.".into())),
            |_, ()| {},
        );
    }

    /// Shows an attachment: here for an image, else in its own program.
    pub fn open_file(&self, id: &MailId, at: usize, name: String) {
        let id = id.clone();
        match files::kind(&name) {
            files::Kind::Picture => self.ask(
                move |accounts| {
                    let bytes = accounts.attachment(&id, at)?;
                    if !files::is_light(&bytes) {
                        return Err(Error::Refused("Cette animation est trop lourde. Tu peux l'enregistrer.".into()));
                    }
                    // Whole at once: decoded later (`decode_image_kept`), zgx
                    // never draws it again over a page of WebView2.
                    let drawn = zgx_gpu::assets::decode_image(&bytes);
                    drawn.map_err(|_| Error::Refused("Cette image ne se lit pas. Tu peux l'enregistrer.".into()))
                },
                move |app, image| {
                    app.picture.set(Some((name, image)));
                },
            ),
            files::Kind::Document => self.ask(
                move |accounts| {
                    let data = crate::data_folder().ok_or(Error::Missing)?;
                    let bytes = accounts.attachment(&id, at)?;
                    files::open(&data, &name, &bytes)
                        .map_err(|error| Error::Refused(format!("Le fichier ne s'ouvre pas : {error}.")))
                },
                |_, ()| {},
            ),
            files::Kind::Other => self.toast(
                Kind::Failed,
                "Ce fichier ne s'ouvre pas d'ici",
                Some("Il peut lancer un programme. Enregistre-le seulement si tu l'attendais.".into()),
                None,
            ),
        }
    }

    /// Has the person say where an attachment goes, and puts it there.
    pub fn ask_where_to_save(&self, id: &MailId, at: usize, name: String) {
        let Some(platform) = self.clipboard.borrow().clone() else { return };
        let picker = FilePicker {
            title: match files::kind(&name) {
                files::Kind::Other => "Enregistrer un fichier qui peut lancer un programme".into(),
                _ => "Enregistrer la pièce jointe".into(),
            },
            directory: files::downloads(),
            file_name: Some(name),
            ..Default::default()
        };
        let (app, id) = (self.clone(), id.clone());
        self.tasks.spawn(async move {
            if let Ok(Some(path)) = platform.0.save_file(picker).await {
                app.save_file(&id, at, path);
            }
        });
    }

    fn save_file(&self, id: &MailId, at: usize, path: PathBuf) {
        let id = id.clone();
        let is_risky = path.file_name().is_none_or(|name| files::kind(&name.to_string_lossy()) == files::Kind::Other);
        self.ask(
            move |accounts| {
                let bytes = accounts.attachment(&id, at)?;
                files::save(&path, &bytes)
                    .map_err(|error| Error::Refused(format!("Le fichier n'est pas enregistré : {error}.")))
            },
            move |app, ()| {
                let warning = "Il peut lancer un programme : ne l'ouvre que si tu l'attendais.".to_owned();
                app.toast(Kind::Done, "Fichier enregistré", is_risky.then_some(warning), None);
            },
        );
    }

    // ------------------------------------------------------------- writing --

    pub fn write(&self) {
        self.write_with(Draft::default());
    }

    /// Begins a mail with what is known of it, as a link gives it.
    pub fn write_with(&self, start: Draft) {
        let listed = self.only.get_untracked();
        // Not from a mailbox that its service keeps from sending.
        let able = || self.lines.iter().find(|line| !line.blocked.get()).or(self.lines.first());
        if let Some(from) = listed.or_else(|| able().map(|line| line.number)) {
            let start = signing::signed(start, &self.signature(from), false);
            self.start_writing("Nouveau mail", None, from, start);
        }
    }

    /// Opens a mail from the list, in the place of the one being written.
    pub fn choose(&self, id: &MailId) {
        self.stop_writing();
        self.open(id);
    }

    /// Answers a mail, or goes on with it when it is a draft.
    pub fn reply(&self, mail: &Arc<Summary>) {
        self.answer(&self.latest(mail), ANSWER, |app, message| reply::reply(message, app.address_of(&message.id)));
    }

    /// Answers one mail of a conversation, not its latest.
    pub fn answer_to(&self, message: &Message) {
        self.answer(&message.id, ANSWER, |app, message| reply::reply(message, app.address_of(&message.id)));
    }

    /// Answers everyone the mail went to. With no one else, it is a reply.
    pub fn reply_all(&self, mail: &Arc<Summary>) {
        self.answer(&self.latest(mail), ANSWER_ALL, |app, message| {
            reply::reply_all(message, app.address_of(&message.id))
        });
    }

    /// What the mails of an account end with.
    pub fn signature(&self, account: u32) -> Signature {
        self.line(account).map(|line| self.preferences.signature(&line.owner.address)).unwrap_or_default()
    }

    pub fn answer_all_to(&self, message: &Message) {
        self.answer(&message.id, ANSWER_ALL, |app, message| reply::reply_all(message, app.address_of(&message.id)));
    }

    pub fn forward_on(&self, message: &Message) {
        self.answer(&message.id, "Transférer", |_, message| reply::forward(message));
    }

    pub fn forward(&self, mail: &Arc<Summary>) {
        self.answer(&self.latest(mail), "Transférer", |_, message| reply::forward(message));
    }

    /// Of the conversation of a line, the mail that is answered.
    fn latest(&self, mail: &Arc<Summary>) -> MailId {
        let thread = self.thread_of(&mail.id);
        thread.and_then(|thread| thread.all.last().map(|mail| mail.id.clone())).unwrap_or_else(|| mail.id.clone())
    }

    fn answer(&self, mail: &MailId, title: &'static str, draft: fn(&App, &Message) -> Draft) {
        self.stop_writing();
        let is_answer = [ANSWER, ANSWER_ALL].contains(&title);
        self.with_message(mail, move |app, message| {
            if message.folder == Role::Drafts {
                return app.edit(message);
            }
            let answers = is_answer.then(|| message.id.clone());
            let draft = Draft { answers, ..draft(app, message) };
            let draft = signing::signed(draft, &app.signature(message.id.account), true);
            match is_answer {
                true => app.start_writing(title, None, message.id.account, draft),
                false => app.start_with_files(title, None, message, draft),
            }
        });
    }

    /// Begins a mail with the files of another. Those of a draft of here are
    /// already its own.
    fn start_with_files(&self, title: &'static str, id: Option<MailId>, message: &Message, start: Draft) {
        let from = message.id.account;
        if message.attachments.is_empty() || !start.files.is_empty() {
            return self.start_writing(title, id, from, start);
        }
        let (data, source) = (self.preferences.data.clone(), message.id.clone());
        let names: Vec<String> = message.attachments.iter().map(|file| file.name.clone()).collect();
        let without = (id.clone(), start.clone());
        // Another mail may have been begun meanwhile.
        let is_free = |app: &App| app.writing.with_untracked(Option::is_none);
        self.ask_or(
            move |accounts| {
                let mut files = Vec::new();
                for (at, name) in names.iter().enumerate() {
                    files.push(files::join_bytes(data.as_deref(), name, &accounts.attachment(&source, at)?)?);
                }
                Ok(files)
            },
            move |app, files| {
                if is_free(app) {
                    app.start_writing(title, id, from, Draft { files, ..start });
                }
            },
            move |app, error| {
                if is_free(app) {
                    app.start_writing(title, without.0, from, without.1);
                    app.tell_writing(format!("Les pièces jointes n'ont pas pu être reprises. {error}"));
                }
            },
        );
    }

    fn tell_writing(&self, problem: String) {
        if let Some(Shown(writing)) = self.writing.get_untracked() {
            writing.problem.set(Some(problem));
        }
    }

    /// Has files of this computer go with the mail being written.
    pub fn join(&self, chosen: Vec<PathBuf>) {
        let Some(shown) = self.writing.get_untracked().filter(|shown| !shown.0.leaving.get()) else { return };
        if chosen.is_empty() {
            return;
        }
        let data = self.preferences.data.clone();
        shown.0.problem.set(None);
        shown.0.joining.update(|count| *count += 1);
        let before = shown.0.files.with_untracked(|files| files.iter().map(|file| file.bytes).sum());
        let failed = shown.clone();
        self.ask_or(
            move |_| files::join(data.as_deref(), before, &chosen),
            move |_, files| {
                shown.0.joining.update(|count| *count -= 1);
                shown.0.files.update(|all| all.extend(files));
            },
            move |_, error| {
                failed.0.joining.update(|count| *count -= 1);
                failed.0.problem.set(Some(error.to_string()));
            },
        );
    }

    /// Takes a file off the mail being written. Its copy stays until the app
    /// starts again: the draft may be put back as it was.
    pub fn unjoin(&self, file: &Joined) {
        if let Some(Shown(writing)) = self.writing.get_untracked() {
            writing.files.update(|files| files.retain(|one| one.path != file.path));
        }
    }

    /// Goes on with a draft.
    pub fn edit_draft(&self, mail: &Arc<Summary>) {
        if mail.folder == Role::Drafts {
            self.stop_writing();
            self.with_message(&mail.id, |app, message| app.edit(message));
        }
    }

    fn edit(&self, message: &Message) {
        let Message { id, to, cc, bcc, subject, body, answers, instead_of, files, bold, .. } = message.clone();
        self.keep_from_leaving(&id);
        let draft = Draft { to, cc, bcc, subject, body, answers, instead_of, files, bold };
        self.start_with_files("Brouillon", Some(id.clone()), message, draft);
    }

    /// Does something with the whole of a mail, read first unless it is open.
    fn with_message(&self, id: &MailId, act: impl FnOnce(&Self, &Message) + 'static) {
        let opened = self.opened.get_untracked();
        match opened.as_ref().and_then(|opened| opened.messages.iter().find(|message| message.id == *id)) {
            Some(message) => act(self, message),
            _ => {
                let id = id.clone();
                self.ask(
                    move |accounts| accounts.read(&id),
                    // Another mail may have been begun meanwhile.
                    |app, message| {
                        if app.writing.with_untracked(Option::is_none) {
                            act(app, &message);
                        }
                    },
                );
            }
        }
    }

    fn start_writing(&self, title: &'static str, id: Option<MailId>, from: u32, start: Draft) {
        self.stop_writing();
        self.show_writing(title, id, from, start);
    }

    fn show_writing(&self, title: &'static str, id: Option<MailId>, from: u32, start: Draft) {
        let r = &self.runtime;
        let Draft { to, cc, bcc, subject, body, files, bold, .. } = start.clone();
        let opened = id.clone().map(|id| (id, start.clone()));
        let writing = Writing {
            title,
            kept: Arc::new(Mutex::new(Kept { opened, id: id.clone(), is_changed: false, is_over: false })),
            saved: RefCell::new((id.as_ref().map(|id| id.account), start.clone())),
            is_kept: Cell::new(false),
            saving: Cell::new(false),
            is_unsaved: Cell::new(false),
            id,
            start,
            from: r.signal(from),
            to: r.signal(to),
            cc: r.signal(cc),
            bcc: r.signal(bcc),
            subject: r.signal(subject),
            body: r.signal(body),
            bold: r.signal(bold),
            signed: RefCell::new((from, self.signature(from))),
            files: r.signal(files),
            joining: r.signal(0),
            problem: r.signal(None),
            leaving: Cell::new(false),
        };
        self.writing.set(Some(Shown(Rc::new(writing))));
        self.ask(
            |accounts| Ok(accounts.people()),
            |app, people| {
                app.people.set(people);
            },
        );
    }

    /// Gives the keyboard back to the list, not to the next button.
    fn leave_writing(&self) {
        if let Some(pane) = self.pane.take() {
            pane.blur();
        }
        self.writing.set(None);
    }

    /// Puts the mail aside, among the drafts if anything was typed.
    pub fn stop_writing(&self) {
        let Some(Shown(writing)) = self.writing.get_untracked() else { return };
        self.leave_writing();
        // Being sent: it shows again if it cannot leave.
        if writing.leaving.get() {
            return;
        }
        match writing.changed() {
            Some(draft) => self.save(&writing, draft, |app| app.tell("Brouillon enregistré")),
            None => self.forget(&writing),
        }
    }

    /// Saves the mail being written now and then, so that neither a crash nor a
    /// power cut loses it.
    fn keep_what_is_written(&self) {
        let app = self.clone();
        self.tasks.spawn(async move {
            while !app.closed.get() {
                zgx::timer::sleep(KEEP_EVERY).await;
                if let Some(shown) = app.writing.get_untracked() {
                    app.keep(shown);
                }
            }
        });
    }

    fn keep(&self, shown: Shown) {
        let writing = &shown.0;
        let Some((from, draft)) = writing.unsaved().filter(|_| !writing.saving.replace(true)) else { return };
        let is_new = !writing.is_kept.replace(true);
        let (kept, as_saved) = (writing.kept.clone(), draft.clone());
        let failed = shown.clone();
        self.ask_or(
            move |accounts| {
                let mut kept = hold(&kept);
                if kept.is_over { Ok(()) } else { kept.save(accounts, from, draft).map(drop) }
            },
            move |app, ()| {
                let writing = &shown.0;
                writing.saving.set(false);
                // Unless it was abandoned meanwhile.
                if writing.is_kept.get() {
                    writing.saved.replace((Some(from), as_saved));
                }
                if writing.is_unsaved.take() {
                    writing.problem.set(None);
                }
                if is_new {
                    app.refresh();
                }
            },
            move |_, error| {
                let writing = &failed.0;
                writing.saving.set(false);
                writing.is_unsaved.set(true);
                writing.problem.set(Some(format!("Le brouillon ne s'enregistre pas. {error}")));
            },
        );
    }

    /// Undoes what was saved by itself of a mail that is not to be kept.
    fn forget(&self, writing: &Writing) {
        if !writing.leaving.get() && writing.is_kept.take() {
            writing.saved.replace((writing.id.as_ref().map(|id| id.account), writing.start.clone()));
            let kept = writing.kept.clone();
            self.ask(move |accounts| hold(&kept).forget(accounts), |app, ()| app.refresh());
        }
    }

    /// Hands the mail over, then asks for it to leave at once.
    pub fn send(&self) {
        let Some(shown) = self.writing.get_untracked() else { return };
        let writing = &shown.0;
        if writing.joining.get_untracked() > 0 {
            writing.problem.set(Some("Les fichiers se joignent encore. Réessaie dans un instant.".into()));
            return;
        }
        if writing.leaving.replace(true) {
            return;
        }
        writing.problem.set(None);
        writing.is_unsaved.set(false);
        self.handing.update(|count| count + 1);
        let (kept, from, draft) = (writing.kept.clone(), writing.from.get_untracked(), writing.draft());
        let still = shown.clone();
        let delay = Duration::from_secs(self.preferences.send_delay.get_untracked().into());
        if !delay.is_zero() {
            let held = Held {
                number: self.count(),
                title: writing.title,
                id: None,
                from,
                draft: draft.clone(),
                toast: Cell::new(0),
            };
            // A draft until it leaves: nothing can lose it.
            return self.ask_or(
                move |accounts| {
                    let mut kept = hold(&kept);
                    let id = accounts.hold(kept.place(from).as_ref(), from, draft)?;
                    kept.settle(accounts, Some(id.clone()));
                    kept.leave(accounts, from);
                    Ok(id)
                },
                move |app, saved| {
                    app.handing.update(|count| count - 1);
                    if app.writing.with_untracked(|now| now.as_ref() == Some(&shown)) {
                        app.leave_writing();
                    }
                    app.refresh();
                    app.hold(Held { id: Some(saved), ..held }, delay);
                },
                move |app, error| app.not_sent(still, error),
            );
        }
        self.ask_or(
            move |accounts| {
                let mut kept = hold(&kept);
                let id = kept.place(from);
                accounts.send(id.as_ref(), from, draft)?;
                kept.settle(accounts, id);
                kept.leave(accounts, from);
                Ok(())
            },
            move |app, ()| {
                app.handing.update(|count| count - 1);
                // Closed meanwhile, another may be open.
                if app.writing.with_untracked(|now| now.as_ref() == Some(&shown)) {
                    app.leave_writing();
                }
                app.handed_over(from);
            },
            move |app, error| app.not_sent(still, error),
        );
    }

    /// Shows the mail again, with why it does not leave.
    fn not_sent(&self, shown: Shown, error: Error) {
        self.handing.update(|count| count - 1);
        self.stay();
        shown.0.leaving.set(false);
        shown.0.problem.set(Some(error.to_string()));
        if self.writing.with_untracked(|now| now.as_ref() != Some(&shown)) {
            self.stop_writing();
            self.writing.set(Some(shown));
        }
    }

    /// Sends the mail of an agent that is shown, or drops it.
    pub fn decide(&self, send: bool) {
        let Some(request) = self.request.get_untracked() else { return };
        self.request.set(None);
        let from = request.id.account;
        self.handing.update(|count| count + 1);
        self.ask_or(
            move |accounts| accounts.of(from)?.answer(&request, send),
            move |app, ()| {
                app.handing.update(|count| count - 1);
                app.requests.set(app.accounts.requests());
                match send {
                    true => app.handed_over(from),
                    false => app.tell("Refusé, le mail ne partira pas"),
                }
            },
            |app, error| {
                app.handing.update(|count| count - 1);
                app.stay();
                app.fail(error);
            },
        );
    }

    /// A mail of this account waits for its server.
    fn handed_over(&self, from: u32) {
        let Some(line) = self.line(from) else { return };
        line.waiting.update(|waiting| *waiting += 1);
        if line.link.get_untracked() == Link::Offline {
            let about = "Il partira tout seul dès le retour d'internet.".to_owned();
            self.toast(Kind::Done, "Mail en attente", Some(about), None);
        }
        self.refresh();
        self.exchange_of(line, false);
        self.exchange_of(line, true);
    }

    fn hold(&self, held: Held, delay: Duration) {
        if self.closing.with_untracked(Option::is_some) {
            return self.hand_over(held);
        }
        let number = held.number;
        self.sending.borrow_mut().push(held);
        let back = {
            let app = self.clone();
            move || app.take_back(number)
        };
        let title = format!("Envoi dans {} secondes", delay.as_secs());
        let toast = self.toast_for(delay, Kind::Done, &title, None, Some(Rc::new(back)));
        if let Some(held) = self.sending.borrow().last() {
            held.toast.set(toast);
        }
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(delay).await;
            if let Some(held) = app.held(number) {
                app.hand_over(held);
            }
        });
    }

    /// Has a mail leave whose delay is over.
    fn hand_over(&self, held: Held) {
        let Held { title, id, from, draft, .. } = held;
        let again = (id.clone(), draft.clone());
        self.handing.update(|count| count + 1);
        self.ask_or(
            move |accounts| accounts.send(id.as_ref(), from, draft),
            move |app, ()| {
                app.handing.update(|count| count - 1);
                app.handed_over(from);
            },
            move |app, error| {
                app.handing.update(|count| count - 1);
                app.stay();
                app.stop_writing();
                app.show_writing(title, again.0, from, again.1);
                app.writing.with_untracked(|now| now.as_ref().map(|now| now.0.problem.set(Some(error.to_string()))));
            },
        );
    }

    fn is_sending(&self) -> bool {
        self.handing.get() > 0
            || !self.sending.borrow().is_empty()
            || self.lines.iter().any(|line| line.waiting.get_untracked() > 0)
    }

    /// Whether the app may close at once. With mails still to leave, they do so
    /// now, and `end` closes it after. Asked again meanwhile, it closes: they
    /// leave as it opens again.
    pub fn may_close(&self, end: Rc<dyn Fn()>) -> bool {
        if self.closing.with_untracked(Option::is_some) || !self.is_sending() {
            return true;
        }
        self.end.replace(Some(end));
        self.closing.set(Some(Closing::Sending));
        for held in self.sending.take() {
            self.toasts.leave(held.toast.get());
            self.hand_over(held);
        }
        for line in self.lines.iter().filter(|line| line.waiting.get_untracked() > 0) {
            self.exchange_of(line, false);
        }
        let app = self.clone();
        self.tasks.spawn(async move {
            while app.closing.with_untracked(Option::is_some) && !app.closed.get() {
                if !app.is_sending() {
                    return app.close_now();
                }
                // The server was asked, and one is still there.
                let is_idle = |line: &Rc<Line>| !line.exchanging.get_untracked();
                let stuck = app.handing.get() == 0
                    && app.lines.iter().filter(|line| line.waiting.get_untracked() > 0).all(is_idle);
                app.closing.set(Some(if stuck { Closing::Stuck } else { Closing::Sending }));
                zgx::timer::sleep(CLOSE_EVERY).await;
            }
        });
        false
    }

    /// Closes, whatever is still to leave.
    pub fn close_now(&self) {
        let end = self.end.borrow().clone();
        if let Some(end) = end {
            end();
        }
    }

    /// Does not close after all.
    pub fn stay(&self) {
        self.closing.set(None);
    }

    fn held(&self, number: u64) -> Option<Held> {
        let mut sending = self.sending.borrow_mut();
        let at = sending.iter().position(|held| held.number == number)?;
        Some(sending.remove(at))
    }

    /// A draft that is deleted or written again does not leave as it was.
    fn keep_from_leaving(&self, id: &MailId) {
        let number = self.sending.borrow().iter().find(|held| held.id.as_ref() == Some(id)).map(|held| held.number);
        if let Some(held) = number.and_then(|number| self.held(number)) {
            self.toasts.leave(held.toast.get());
        }
    }

    /// Goes on writing a mail that was about to leave.
    fn take_back(&self, number: u64) {
        match self.held(number) {
            Some(Held { title, id, from, draft, toast, .. }) => {
                self.toasts.leave(toast.get());
                self.stop_writing();
                self.show_writing(title, id, from, draft);
            }
            None => self.tell("Trop tard, le mail est parti"),
        }
    }

    /// Hands over at once those that wait, and keeps the one being written: the
    /// app is closing. They leave now or as it opens again.
    pub fn let_go(&self) {
        if let Some(Shown(writing)) = self.writing.get_untracked() {
            self.writing.set(None);
            // Being sent, it is in the hands of the worker thread.
            if !writing.leaving.get() {
                let (from, mut kept) = (writing.from.get_untracked(), hold(&writing.kept));
                kept.is_over = true;
                if let Some(draft) = writing.changed() {
                    if kept.save(&self.accounts, from, draft).is_ok() {
                        kept.leave(&self.accounts, from);
                    }
                } else if writing.is_kept.get() {
                    let _ = kept.forget(&self.accounts);
                }
            }
        }
        for Held { id, from, draft, .. } in self.sending.take() {
            // Else it stays among the drafts.
            let _ = self.accounts.send(id.as_ref(), from, draft);
        }
    }

    fn save(&self, writing: &Writing, draft: Draft, then: impl FnOnce(&App) + 'static) {
        let (kept, from) = (writing.kept.clone(), writing.from.get_untracked());
        self.ask(
            move |accounts| {
                let mut kept = hold(&kept);
                let id = kept.save(accounts, from, draft)?;
                kept.leave(accounts, from);
                Ok(id)
            },
            move |app, id| {
                app.refresh();
                if app.selected.with_untracked(|now| now.as_ref() == Some(&id)) {
                    app.read(conversation::MOST, None);
                }
                then(app);
            },
        );
    }

    /// Leaves the mail without saving it, with a way back.
    pub fn drop_writing(&self) {
        let Some(writing) = self.writing.get_untracked() else { return };
        self.leave_writing();
        self.forget(&writing.0);
        if writing.0.draft() != writing.0.start {
            let app = self.clone();
            let back = move || {
                app.stop_writing();
                app.writing.set(Some(writing.clone()));
            };
            self.toast(Kind::Done, "Modifications abandonnées", None, Some(Rc::new(back)));
        }
    }
}

/// Reading a signal without following it.
pub trait Peek<T> {
    fn get_untracked(&self) -> T;
}

impl<T: Clone + 'static> Peek<T> for Signal<T> {
    fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::Trial;
    use mail_data::{Mailbox, demo::Demo};

    #[test]
    fn no_two_accounts_have_the_same_letter() {
        assert_eq!(marks(&["ines@a.example", "jean@a.example"]), ["I", "J"]);
        assert_eq!(marks(&["jean@a.example", "jean.pro@a.example", "j@j.j"]), ["J", "E", "3"]);
    }

    fn draft(subject: &str) -> Draft {
        Draft { to: "lea@studio.example".into(), subject: subject.into(), body: "Bonjour".into(), ..Draft::default() }
    }

    /// Hands a mail over, which leaves in a second, and answers its draft.
    fn about_to_leave(here: &Trial, subject: &str) -> Arc<Summary> {
        here.app.preferences.send_delay.set(1);
        here.app.write_with(draft(subject));
        here.app.send();
        here.until("il attend", || !here.app.sending.borrow().is_empty());
        here.found(Role::Drafts, subject).remove(0)
    }

    const DELAY: Duration = Duration::from_millis(1500);

    #[test]
    fn a_mail_leaves_after_its_delay() {
        let here = Trial::new();
        about_to_leave(&here, "Part");
        assert!(here.found(Role::Sent, "Part").is_empty());
        here.until("il part", || here.found(Role::Sent, "Part").len() == 1);
        assert!(here.found(Role::Drafts, "Part").is_empty());
    }

    #[test]
    fn a_mail_deleted_before_it_leaves_stays_deleted() {
        let here = Trial::new();
        let mail = about_to_leave(&here, "Supprimé");
        here.app.delete(std::slice::from_ref(&mail));
        here.go_on(DELAY);
        let count = |role| here.found(role, "Supprimé").len();
        assert_eq!([Role::Sent, Role::Drafts, Role::Trash].map(count), [0, 0, 1]);
    }

    #[test]
    fn a_mail_written_again_before_it_leaves_waits_for_the_person() {
        let here = Trial::new();
        let mail = about_to_leave(&here, "Corrigé");
        here.app.edit_draft(&mail);
        here.until("il s'ouvre", || here.app.writing.get_untracked().is_some());
        here.go_on(DELAY);
        let count = |role| here.found(role, "Corrigé").len();
        assert_eq!([Role::Sent, Role::Drafts].map(count), [0, 1]);
        assert!(here.app.writing.get_untracked().is_some());
    }

    #[test]
    fn mails_chosen_together_change_together_and_come_back_at_once() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let all = app.items.get_untracked();
        assert!(all.len() > 5);
        let id = |at: usize| all[at].id.clone();
        let chosen = || app.chosen().iter().map(|mail| mail.id.clone()).collect::<Vec<_>>();
        let ctrl = Modifiers { control: true, ..Default::default() };
        let shift = Modifiers { shift: true, ..Default::default() };
        // The one open is among them.
        app.press(&id(1), Modifiers::default());
        app.press(&id(3), ctrl);
        assert_eq!(chosen(), [id(1), id(3)]);
        app.press(&id(1), ctrl);
        assert_eq!(chosen(), [id(3)]);
        app.press(&id(4), ctrl);
        app.press(&id(2), shift);
        assert_eq!(chosen(), [id(2), id(3), id(4)]);
        app.press(&id(5), shift);
        assert_eq!(chosen(), [id(4), id(5)]);
        // Leaving them comes before leaving the mail open.
        assert!(app.go_back() && !app.is_marking() && app.is_open(&id(1)));

        app.press(&id(2), ctrl);
        app.press(&id(4), shift);
        app.press(&id(1), Modifiers { control: true, shift: true, ..Default::default() });
        assert_eq!(chosen(), [id(1), id(2), id(3), id(4)]);
        app.with_chosen(App::delete);
        let left = || app.items.with_untracked(Vec::len);
        assert_eq!((left(), app.is_marking()), (all.len() - 4, false));
        here.until("c'est fait", || !app.undos.borrow().is_empty());
        here.go_on(Duration::from_millis(50));
        assert_eq!(left(), all.len() - 4);
        app.undo_last();
        here.until("ils reviennent", || left() == all.len());
        assert!(app.undos.borrow().is_empty());

        // The search tells where each part of what is left begins.
        app.sections.set(vec![(0, Found::People), (3, Found::Text)]);
        app.press(&id(0), ctrl);
        app.press(&id(4), ctrl);
        app.with_chosen(App::archive);
        assert_eq!(app.sections.get_untracked()[1].0, 2);
    }

    #[test]
    fn the_mail_open_stays_while_others_are_chosen() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let id = |at: usize| app.items.with_untracked(|items| items[at].id.clone());
        let (first, second, third) = (id(1), id(2), id(3));
        let ctrl = Modifiers { control: true, ..Default::default() };
        app.press(&first, Modifiers::default());
        here.until("il s'ouvre", || app.opened.get_untracked().is_some());
        let shows = || app.is_open(&first) && app.opened.get_untracked().is_some_and(|opened| opened.has(&first));
        app.mark_all();
        assert!(shows() && app.is_marking());
        // One press of Escape, said twice.
        assert!(app.escape() && app.escape());
        assert!(shows() && !app.is_marking());
        // Without the one open, which leaves nothing when they go.
        app.press(&second, ctrl);
        app.press(&first, ctrl);
        app.press(&third, ctrl);
        app.with_chosen(App::delete);
        assert!(shows() && !app.is_marking());
        assert!(app.position_of(&second).is_none() && app.position_of(&third).is_none());
        // What is over the mail is for it alone, and leaves the others chosen.
        let (next, after) = (id(2), id(3));
        app.press(&next, ctrl);
        app.press(&after, ctrl);
        app.with_current(|app, mail| app.archive(std::slice::from_ref(mail)));
        assert!(app.position_of(&first).is_none() && app.opened.get_untracked().is_none());
        assert_eq!(app.chosen().iter().map(|mail| mail.id.clone()).collect::<Vec<_>>(), [next, after]);
    }

    #[test]
    fn many_mails_do_not_move_before_the_person_is_sure() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let all = app.items.with_untracked(Vec::len);
        assert!(all > MANY);
        app.mark_all();
        assert_eq!(app.chosen().len(), all);
        app.with_chosen(App::delete);
        assert_eq!(app.items.with_untracked(Vec::len), all);
        assert!(app.go_back() && app.crowd.get_untracked().is_none() && app.is_marking());
        app.with_chosen(App::archive);
        app.move_crowd();
        assert!(app.items.with_untracked(Vec::is_empty) && !app.is_marking());
        here.until("c'est fait", || !app.undos.borrow().is_empty());
        app.undo_last();
        here.until("ils reviennent", || app.items.with_untracked(Vec::len) == all);
        // Only those that show.
        app.unread_only.set(true);
        app.relist();
        here.until("les non lus", || app.items.with_untracked(Vec::len) < all);
        app.mark_all();
        assert!(app.chosen().iter().all(|mail| !mail.seen));
    }

    #[test]
    fn closing_the_app_keeps_the_mail_being_written() {
        let here = Trial::new();
        here.app.write_with(Draft::default());
        let Shown(writing) = here.app.writing.get_untracked().unwrap();
        writing.subject.set("Pas fini".into());
        writing.body.set("Le début".into());
        here.app.let_go();
        let kept = here.found(Role::Drafts, "Pas fini");
        assert_eq!(kept.iter().map(|mail| &*mail.preview).collect::<Vec<_>>(), ["Le début"]);
        // Closing twice, or with nothing typed, adds none.
        here.app.let_go();
        here.app.write_with(Draft::default());
        here.app.let_go();
        assert_eq!((here.found(Role::Drafts, "Pas fini").len(), here.found(Role::Drafts, "").len()), (1, 0));
    }

    /// Begins a mail and types in it, until it is saved by itself.
    fn being_written(here: &Trial, start: Draft, body: &str) -> Rc<Writing> {
        here.app.write_with(start);
        let Shown(writing) = here.app.writing.get_untracked().unwrap();
        type_in(here, &writing, body);
        writing
    }

    fn type_in(here: &Trial, writing: &Writing, body: &str) {
        writing.body.set(body.into());
        here.until("il s'enregistre", || writing.unsaved().is_none());
    }

    fn previews(here: &Trial, subject: &str) -> Vec<String> {
        here.found(Role::Drafts, subject).iter().map(|mail| mail.preview.clone()).collect()
    }

    /// The other work asked for is done.
    fn settle(here: &Trial) {
        here.go_on(Duration::from_millis(250));
    }

    #[test]
    fn what_is_written_is_saved_on_the_way_in_one_draft() {
        let here = Trial::new();
        let writing = being_written(&here, draft("Long"), "Un");
        type_in(&here, &writing, "Un deux");
        assert_eq!(previews(&here, "Long"), ["Un deux"]);
        writing.body.set("Un deux trois".into());
        here.app.stop_writing();
        settle(&here);
        assert_eq!(previews(&here, "Long"), ["Un deux trois"]);
        // Nothing typed, nothing saved.
        here.app.write_with(draft("Rien"));
        settle(&here);
        assert!(previews(&here, "Rien").is_empty());
    }

    #[test]
    fn a_mail_begins_with_the_signature_of_its_address() {
        let here = Trial::new();
        let app = &here.app;
        let address = app.lines[0].owner.address.clone();
        let signature = Signature { text: "Zoe\nAtelier".into(), bold: Bold::of(Some(0..3), "Zoe") };
        app.preferences.sign(&address, signature).unwrap();
        app.write_with(Draft { body: String::new(), ..draft("Signé") });
        let Shown(writing) = app.writing.get_untracked().unwrap();
        assert_eq!((writing.body.get_untracked().as_str(), writing.caret()), ("\n\nZoe\nAtelier", 0));
        // Nothing typed, nothing saved.
        app.stop_writing();
        settle(&here);
        assert!(previews(&here, "Signé").is_empty());

        app.write_with(Draft { body: String::new(), ..draft("Signé") });
        let Shown(writing) = app.writing.get_untracked().unwrap();
        type_in(&here, &writing, "Oui\n\nZoe\nAtelier");
        writing.bold.set(Bold::of(Some(0..8), "Oui\n\nZoe"));
        app.stop_writing();
        settle(&here);
        app.edit_draft(&here.found(Role::Drafts, "Signé")[0]);
        here.until("il s'ouvre", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        // Signed once, and typed above.
        assert_eq!((writing.body.get_untracked().as_str(), writing.caret()), ("Oui\n\nZoe\nAtelier", 3));
        assert_eq!(writing.bold.get_untracked(), Bold::of(Some(0..8), "Oui\n\nZoe"));
        app.stop_writing();

        here.until("la liste", || app.loaded.get_untracked());
        let mail = here
            .demo
            .list(&Query {
                place: Place::Folder(Role::Inbox),
                search: None,
                unread_only: false,
                keep: None,
                blocked: Arc::default(),
            })
            .unwrap()[0]
            .clone();
        app.reply(&mail);
        here.until("il s'ouvre", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        let body = writing.body.get_untracked();
        assert!(body.starts_with("\n\nZoe\nAtelier\n\nLe "), "{body}");
        assert_eq!(writing.bold.get_untracked(), Bold::of(Some(2..5), &body));
    }

    #[test]
    fn a_mail_abandoned_leaves_no_draft_and_can_come_back() {
        let here = Trial::new();
        let writing = being_written(&here, draft("Laissé"), "Un");
        here.app.drop_writing();
        settle(&here);
        assert!(previews(&here, "Laissé").is_empty() && here.found(Role::Trash, "Laissé").is_empty());
        here.app.writing.set(Some(Shown(writing.clone())));
        type_in(&here, &writing, "Deux");
        assert_eq!(previews(&here, "Laissé"), ["Deux"]);
        // Emptied, or as it began: there is nothing to keep.
        writing.body.set("Bonjour".into());
        here.app.stop_writing();
        settle(&here);
        assert!(previews(&here, "Laissé").is_empty());
    }

    #[test]
    fn a_draft_abandoned_is_as_it_was() {
        let here = Trial::new();
        being_written(&here, draft("Repris"), "Avant");
        here.app.stop_writing();
        settle(&here);
        here.app.edit_draft(&here.found(Role::Drafts, "Repris")[0]);
        here.until("il s'ouvre", || here.app.writing.get_untracked().is_some());
        let Shown(writing) = here.app.writing.get_untracked().unwrap();
        type_in(&here, &writing, "Après");
        assert_eq!(previews(&here, "Repris"), ["Après"]);
        here.app.drop_writing();
        settle(&here);
        assert_eq!(previews(&here, "Repris"), ["Avant"]);
    }

    #[test]
    fn a_mail_saved_on_the_way_leaves_once() {
        for delay in [0, 1] {
            let here = Trial::new();
            here.app.preferences.send_delay.set(delay);
            being_written(&here, draft("Parti"), "Un");
            here.app.send();
            here.until("il part", || here.found(Role::Sent, "Parti").len() == 1);
            settle(&here);
            assert!(previews(&here, "Parti").is_empty());
        }
    }

    #[test]
    fn closing_the_app_adds_no_second_draft() {
        let here = Trial::new();
        let writing = being_written(&here, draft("Fermé"), "Un");
        writing.body.set("Deux".into());
        here.app.let_go();
        assert_eq!(previews(&here, "Fermé"), ["Deux"]);
    }

    #[test]
    fn a_draft_changes_account_whole() {
        let boxes: Vec<Arc<Demo>> = (1..=2).map(|number| Arc::new(Demo::empty(number, || 0))).collect();
        let all = boxes.iter().map(|one| one.clone() as Arc<dyn Mailbox>).collect();
        let accounts = Accounts::new(all, None).unwrap();
        let count = |at: usize, role| {
            let folders = boxes[at].folders(&Default::default()).unwrap();
            folders.iter().find(|folder| folder.role == role).unwrap().total
        };
        let drafts = || [count(0, Role::Drafts), count(1, Role::Drafts)];
        let start = draft("x");
        let id = accounts.save_draft(None, 1, start.clone()).unwrap();
        let opened = Some((id.clone(), start.clone()));
        let mut kept = Kept { opened, id: Some(id), is_changed: false, is_over: false };
        // The one opened stays until the person is done.
        kept.save(&accounts, 2, start.clone()).unwrap();
        kept.save(&accounts, 2, start.clone()).unwrap();
        assert_eq!(drafts(), [1, 1]);
        kept.save(&accounts, 1, start.clone()).unwrap();
        assert_eq!(drafts(), [1, 0]);
        kept.save(&accounts, 2, start).unwrap();
        kept.forget(&accounts).unwrap();
        assert_eq!(drafts(), [1, 0]);
        kept.save(&accounts, 2, draft("y")).unwrap();
        kept.leave(&accounts, 2);
        assert_eq!((drafts(), count(0, Role::Trash)), ([0, 1], 1));
    }

    #[test]
    fn a_mail_forwarded_keeps_its_files_and_takes_others() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let mail = here.found(Role::Inbox, "Plans du salon, version 3")[0].clone();
        app.forward(&mail);
        here.until("il s'ouvre", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        let names = |files: &[Joined]| files.iter().map(|file| file.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&writing.draft().files), ["plans-salon-v3.pdf", "vue-3d.png"]);

        app.unjoin(&writing.draft().files[0]);
        app.join(vec![writing.draft().files[0].path.clone()]);
        // Not without the one that is being copied.
        app.send();
        assert!(writing.problem.get_untracked().is_some());
        here.until("le fichier est joint", || writing.files.get_untracked().len() == 2);
        app.join(vec![std::env::temp_dir()]);
        here.until("un dossier est refusé", || {
            writing.problem.get_untracked().is_some_and(|why| why.contains("dossier"))
        });
        assert_eq!(names(&writing.draft().files), ["vue-3d.png"; 2]);

        app.stop_writing();
        let subject = &writing.draft().subject;
        here.until("il est gardé", || !here.found(Role::Drafts, subject).is_empty());
        app.edit_draft(&here.found(Role::Drafts, subject)[0]);
        here.until("il s'ouvre encore", || app.writing.get_untracked().is_some());
        let Shown(again) = app.writing.get_untracked().unwrap();
        assert_eq!(again.draft().files, writing.draft().files);
        again.to.set("lea@atelier.example".into());
        app.preferences.send_delay.set(0);
        app.send();
        here.until("il part", || !here.found(Role::Sent, subject).is_empty());
        assert!(here.found(Role::Sent, subject)[0].attached);
    }

    #[test]
    fn everyone_is_answered() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        app.preferences.send_delay.set(0);
        app.write_with(Draft { cc: "max@boite.example, zoe@boite.example".into(), ..draft("Pour trois") });
        app.send();
        here.until("il part", || !here.found(Role::Sent, "Pour trois").is_empty());
        app.reply_all(&here.found(Role::Sent, "Pour trois")[0]);
        here.until("la réponse s'ouvre", || app.writing.get_untracked().is_some_and(|shown| shown.0.is_answer()));
        let answer = app.writing.get_untracked().unwrap().0.draft();
        assert_eq!((answer.to, &*answer.cc), (draft("").to, "max@boite.example, zoe@boite.example"));
    }

    #[test]
    fn a_reply_taken_up_again_still_follows_its_conversation() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let mail = app.items.get_untracked()[0].clone();
        app.reply(&mail);
        here.until("elle s'ouvre", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        writing.subject.set("Plus tard".into());
        app.stop_writing();
        here.until("elle est gardée", || !here.found(Role::Drafts, "Plus tard").is_empty());
        app.edit_draft(&here.found(Role::Drafts, "Plus tard")[0]);
        here.until("elle s'ouvre encore", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        assert_eq!(writing.draft().answers.as_ref(), Some(&mail.id));
        assert!(writing.is_answer());
    }

    #[test]
    fn the_app_closes_once_its_mails_have_left() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let ended = Rc::new(Cell::new(false));
        let end: Rc<dyn Fn()> = Rc::new({
            let ended = ended.clone();
            move || ended.set(true)
        });
        assert!(app.may_close(end.clone()), "rien n'attend");
        about_to_leave(&here, "Vite");
        app.preferences.send_delay.set(60);
        app.write_with(draft("Plus vite"));
        // Not even saved yet.
        app.send();
        assert!(!app.may_close(end.clone()));
        here.until("elle se ferme", || ended.get());
        assert_eq!(["Vite", "Plus vite"].map(|subject| here.found(Role::Sent, subject).len()), [1, 1]);
    }

    #[test]
    fn the_app_that_cannot_send_says_so_before_it_closes() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        here.demo.cut(true);
        let ended = Rc::new(Cell::new(false));
        let end: Rc<dyn Fn()> = Rc::new({
            let ended = ended.clone();
            move || ended.set(true)
        });
        about_to_leave(&here, "Hors ligne");
        assert!(!app.may_close(end.clone()));
        let stuck = || app.closing.get_untracked() == Some(Closing::Stuck);
        here.until("c'est dit", stuck);
        here.go_on(Duration::from_millis(300));
        assert!(stuck() && !ended.get());
        app.stay();
        here.go_on(Duration::from_millis(300));
        assert!(!ended.get());
        // Asked again, then insisted on.
        assert!(!app.may_close(end.clone()) && app.may_close(end.clone()));
        // Back online, it closes by itself.
        here.demo.cut(false);
        app.exchange(false);
        here.until("elle se ferme", || ended.get());
    }

    #[test]
    fn closing_the_app_sends_what_was_to_leave() {
        let here = Trial::new();
        about_to_leave(&here, "À l'heure");
        here.app.let_go();
        assert_eq!([Role::Sent, Role::Drafts].map(|role| here.found(role, "À l'heure").len()), [1, 0]);
    }

    /// Has the conversation with Paul opened. Answers its mails, the oldest
    /// first, and its line.
    fn exchange_open(here: &Trial) -> (Vec<MailId>, usize) {
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let about = |mail: &Arc<Summary>| mail.subject.ends_with("Week-end à la montagne");
        let lines: Vec<_> =
            app.items.with_untracked(|items| (0..items.len()).filter(|at| about(&items[*at])).collect());
        let [at] = *lines else { panic!("une ligne : {lines:?}") };
        let line = app.items.with_untracked(|items| items[at].clone());
        app.open(&line.id);
        here.until("elle s'ouvre", || app.opened.get_untracked().is_some_and(|opened| opened.is_conversation()));
        (app.opened.get_untracked().unwrap().messages.iter().map(|mail| mail.id.clone()).collect(), at)
    }

    fn unread(app: &App, at: usize) -> bool {
        app.items.with_untracked(|items| items.get(at).is_some_and(|mail| !mail.seen))
    }

    #[test]
    fn a_conversation_opens_whole_and_is_read() {
        let here = Trial::new();
        let app = &here.app;
        let (ids, at) = exchange_open(&here);
        let opened = app.opened.get_untracked().unwrap();
        assert_eq!((ids.len(), opened.first, opened.people(0).0.as_str()), (4, 3, "Moi"));
        assert!(unread(app, at));
        here.until("elle est lue", || !unread(app, at));
        // Not read again: its latest mail alone.
        app.with_chosen(App::toggle_seen);
        here.until("à relire", || unread(app, at));
        let left: Vec<_> = app.whole(&[app.current().unwrap()]).iter().map(|mail| mail.seen).collect();
        assert_eq!(left, [false, true]);
    }

    #[test]
    fn a_conversation_leaves_and_comes_back_whole() {
        let here = Trial::new();
        let app = &here.app;
        let (ids, at) = exchange_open(&here);
        let total = app.count_listed();
        app.with_chosen(App::delete);
        assert_eq!((app.count_listed(), app.position_of(&ids[3])), (total - 2, None));
        let deleted = || here.found(Role::Trash, "Re: Week-end à la montagne").len();
        here.until("ses mails reçus partent", || deleted() == 2 && !app.undos.borrow().is_empty());
        // What the person wrote stays among the mails sent.
        assert_eq!(here.found(Role::Sent, "Week-end à la montagne").len(), 1);
        app.undo_last();
        here.until("elle revient", || app.position_of(&ids[3]) == Some(at) && app.is_open(&ids[3]));
        here.until("entière", || app.opened.get_untracked().is_some_and(|opened| opened.messages.len() == 4));
        assert_eq!((deleted(), app.count_listed()), (0, total));
    }

    #[test]
    fn what_comes_in_the_conversation_open_is_told_and_what_is_sent_shows() {
        let here = Trial::new();
        let app = &here.app;
        let (ids, _) = exchange_open(&here);
        let count = || app.opened.get_untracked().map_or(0, |opened| opened.messages.len());
        let new = here.demo.answer(&ids[3].local, "paul@mercier.example", clock::now());
        app.refresh();
        here.until("il est annoncé", || app.fresh.get_untracked() == 1);
        // Its line is another one, still open. It is not read.
        assert_eq!((count(), app.current().unwrap().id.local.clone()), (4, new));
        here.go_on(READ_AFTER + Duration::from_millis(300));
        assert!(!app.current().unwrap().seen);
        app.show_fresh();
        here.until("il se montre", || count() == 5 && app.fresh.get_untracked() == 0);
        assert_eq!(app.opened.get_untracked().unwrap().first, 4);
        here.until("il est lu", || app.current().unwrap().seen);

        // The answer is to the latest one, whichever folder it is in.
        app.preferences.send_delay.set(0);
        app.with_current(App::reply);
        here.until("la réponse", || app.writing.get_untracked().is_some());
        let Shown(writing) = app.writing.get_untracked().unwrap();
        writing.body.set("À vendredi".into());
        app.send();
        here.until("elle se montre", || count() == 6);
        let opened = app.opened.get_untracked().unwrap();
        assert_eq!((opened.people(5).0.as_str(), opened.latest().folder), ("Moi", Role::Sent));
    }

    #[test]
    fn the_mails_of_a_search_open_alone() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        app.query.set("chaînes".into());
        app.relist();
        here.until("les résultats", || app.items.with_untracked(|items| (1..10).contains(&items.len())));
        let id = app.items.with_untracked(|items| items[0].id.clone());
        app.open(&id);
        here.until("il s'ouvre", || app.opened.get_untracked().is_some());
        assert!(!app.opened.get_untracked().unwrap().is_conversation());
    }
}
