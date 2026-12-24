//! What the screens share: the mailbox, what is listed, the mail open.
use crate::{
    clock, reply,
    toaster::{Kind, Toast, Toasts},
};
use mail_data::{
    Before, Change, Draft, Error, Exchange, Folder, Mailbox, Message, Person, Place, Query, Role, Summary,
};
use std::{
    cell::{Cell, RefCell},
    ops::Deref,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use zgx::{
    background::BackgroundPool,
    compose::{NodeHandle, RowAlign},
    reactive::{Runtime, Signal},
};
use zgx_desktop::TaskSpawner;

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
/// Why Microsoft takes no mail from here, for a recent account mostly.
const BLOCKED: &str =
    "Microsoft n'autorise pas cette boîte à envoyer depuis une autre appli que la sienne. Envoie depuis outlook.com.";
/// How often what arrives is shown, the first time.
const SHOW_EVERY: Duration = Duration::from_secs(3);
/// How many changes can be taken back.
const UNDO_MAX: usize = 50;

/// The title over an answer.
const ANSWER: &str = "Répondre";

/// A mail being written.
pub struct Writing {
    pub title: &'static str,
    /// The draft it is saved over.
    id: Option<String>,
    start: Draft,
    pub to: Signal<String>,
    pub subject: Signal<String>,
    pub body: Signal<String>,
    /// Why it could not be sent.
    pub problem: Signal<Option<String>>,
    /// Being handed over: a second press sends nothing more.
    leaving: Cell<bool>,
}

/// The ways out of the mails, to the connection screen.
pub struct Exits {
    pub sign_in: Rc<dyn Fn()>,
    pub leave: Rc<dyn Fn()>,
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

impl Writing {
    fn draft(&self) -> Draft {
        let [to, subject, body] = [&self.to, &self.subject, &self.body].map(Peek::get_untracked);
        Draft { to, subject, body, answers: self.start.answers.clone() }
    }

    /// Where typing starts in the text: above the mail answered, after the
    /// draft continued.
    pub fn caret(&self) -> usize {
        if self.id.is_some() { self.start.body.len() } else { 0 }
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

pub struct Shared {
    mailbox: Arc<dyn Mailbox>,
    /// One worker: what is asked is done in order.
    worker: BackgroundPool,
    /// Another, for what waits on the server.
    courier: BackgroundPool,
    pub runtime: Runtime,
    pub tasks: TaskSpawner,
    pub owner: Person,

    pub folders: Signal<Vec<Folder>>,
    /// The one chosen in the sidebar.
    pub place: Signal<Place>,
    pub query: Signal<String>,
    pub unread_only: Signal<bool>,
    pub items: Signal<Vec<Arc<Summary>>>,
    pub loaded: Signal<bool>,
    pub offset: Signal<f32>,
    /// Answers to an earlier question are dropped.
    turn: Cell<u64>,

    pub selected: Signal<Option<String>>,
    pub message: Signal<Option<Rc<Message>>>,
    pub writing: Signal<Option<Shown>>,
    pub help: Signal<bool>,
    pub account: Signal<bool>,
    pub toasts: Toasts,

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
    /// The account is being left: nothing more is asked of its mailbox.
    closed: Cell<bool>,
    exits: Exits,

    /// The latest changes, with a number for a message to take back its own.
    undos: RefCell<Vec<(u64, Before)>>,
    changes: Cell<u64>,

    pub list: RefCell<Option<NodeHandle>>,
    pub search: RefCell<Option<NodeHandle>>,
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
    pub fn new(mailbox: Arc<dyn Mailbox>, r: &Runtime, tasks: &TaskSpawner, exits: Exits) -> Result<Self, String> {
        let app = Self(Rc::new(Shared {
            owner: mailbox.owner(),
            worker: BackgroundPool::new(1, 256).map_err(|error| error.to_string())?,
            courier: BackgroundPool::new(1, 4).map_err(|error| error.to_string())?,
            runtime: r.clone(),
            tasks: tasks.clone(),
            folders: r.signal(Vec::new()),
            place: r.signal(Place::Folder(Role::Inbox)),
            query: r.signal(String::new()),
            unread_only: r.signal(false),
            items: r.signal(Vec::new()),
            loaded: r.signal(false),
            offset: r.signal(0.),
            turn: Cell::new(0),
            selected: r.signal(None),
            message: r.signal(None),
            writing: r.signal(None),
            help: r.signal(false),
            account: r.signal(false),
            toasts: Toasts::new(r),
            link: r.signal(Link::Starting),
            exchanging: r.signal(false),
            waiting: r.signal(0),
            held: Cell::new(0),
            blocked: Cell::new(false),
            next: Cell::new(None),
            telling: Cell::new(false),
            closed: Cell::new(false),
            exits,
            undos: RefCell::default(),
            changes: Cell::new(0),
            list: RefCell::default(),
            search: RefCell::default(),
            mailbox,
        }));
        app.refresh();
        app.keep_up_to_date();
        Ok(app)
    }

    // ------------------------------------------------------------- working --

    /// Asks the mailbox on the worker thread, then tells `then` on this one.
    /// An error shows as a message.
    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Mailbox) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, T) + 'static,
    ) {
        self.ask_or(work, then, |app, error| app.fail(error));
    }

    /// As `ask`, with `otherwise` hearing the error.
    fn ask_or<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Mailbox) -> Result<T, Error> + Send + 'static,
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
        work: impl FnOnce(&dyn Mailbox) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, Result<T, Error>) + 'static,
    ) {
        if self.closed.get() {
            return;
        }
        let (app, mailbox) = (self.clone(), self.mailbox.clone());
        let job = pool.spawn(move || work(&*mailbox));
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
        self.toast(Kind::Failed, "L'action a échoué", Some(error.to_string()), None);
    }

    fn toast(&self, kind: Kind, title: &str, about: Option<String>, undo: Option<Rc<dyn Fn()>>) {
        let stays = Duration::from_secs(if kind == Kind::Failed { 10 } else { 5 });
        self.toasts.show(self, Toast { kind, title: title.to_owned(), about, undo, stays });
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
                app.exchange(true);
                zgx::timer::sleep(ASK_EVERY).await;
            }
        });
    }

    /// Sends what waits, and with `whole` brings the rest up to date.
    pub fn exchange(&self, whole: bool) {
        if self.exchanging.get_untracked() {
            self.next.set(Some(whole || self.next.get() == Some(true)));
            return;
        }
        self.exchanging.set(true);
        if self.link.get_untracked() == Link::Starting {
            self.show_arrivals();
        }
        self.ask_on(
            &self.courier,
            move |mailbox| mailbox.exchange(whole),
            move |app, answer| {
                app.exchanging.set(false);
                app.exchanged(answer, whole);
                app.refresh();
                if let Some(whole) = app.next.take() {
                    app.exchange(whole);
                }
            },
        );
    }

    /// Shows what the first exchange brings while it goes on.
    fn show_arrivals(&self) {
        let app = self.clone();
        self.tasks.spawn(async move {
            loop {
                zgx::timer::sleep(SHOW_EVERY).await;
                if !app.exchanging.get_untracked() || app.closed.get() {
                    return;
                }
                app.refresh();
            }
        });
    }

    fn exchanged(&self, answer: Result<Exchange, Error>, whole: bool) {
        let Exchange { sent, waiting, refused, held, blocked } = match answer {
            Ok(exchange) => {
                if whole {
                    self.link.set(Link::UpToDate(clock::now()));
                }
                exchange
            }
            Err(Error::Offline) => {
                self.link.set(Link::Offline);
                return;
            }
            Err(error) => {
                let link = Link::Failed(error.to_string());
                // Said once, then in the sidebar for as long as it lasts.
                if self.link.with_untracked(|now| *now != link) {
                    self.toast(Kind::Failed, "Les mails n'arrivent plus", Some(error.to_string()), None);
                }
                self.link.set(link);
                return;
            }
        };
        self.waiting.set(waiting);
        // Each whole exchange counts them again: said when there are more.
        if whole && held > self.held.replace(held) {
            let about = "Ce que tu viens de changer se voit ici, mais pas encore dans ta boîte mail.".to_owned();
            self.toast(Kind::Failed, "La boîte mail n'a pas suivi", Some(about), None);
        }
        match sent {
            0 => {}
            1 => self.tell("Mail envoyé"),
            _ => self.tell(&format!("{sent} mails envoyés")),
        }
        // Said on connecting, and again for each mail that stays.
        if blocked && !self.blocked.replace(true) && refused.is_empty() {
            let about = format!("{BLOCKED} Recevoir, lire et ranger marchent.");
            self.toast(Kind::Failed, "Tu ne peux pas encore envoyer d'ici", Some(about), None);
        }
        for subject in refused {
            let why = if blocked { BLOCKED } else { "Vérifie l'adresse." };
            let about = format!("{why} « {subject} » est de nouveau dans les brouillons.");
            self.toast(Kind::Failed, "Un mail n'est pas parti", Some(about), None);
        }
    }

    /// Tells the server soon about a change made here.
    fn tell_server(&self) {
        if self.telling.replace(true) {
            return;
        }
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(TELL_AFTER).await;
            app.telling.set(false);
            app.exchange(true);
        });
    }

    /// Asks for the access to the mailbox again. Everything stays here.
    pub fn sign_in(&self) {
        self.closed.set(true);
        (self.exits.sign_in)();
    }

    /// Takes the account and its mails off this computer.
    pub fn leave(&self) {
        self.closed.set(true);
        (self.exits.leave)();
    }

    // ---------------------------------------------------------------- list --

    /// Where the list is from: a search looks everywhere.
    pub fn listed(&self) -> Place {
        if self.query.with(|query| query.trim().is_empty()) { self.place.get() } else { Place::Everywhere }
    }

    /// Reads the list and the counts again. What is shown stays meanwhile.
    pub fn refresh(&self) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let query = self.runtime.untracked(|| Query {
            place: self.listed(),
            text: self.query.get(),
            unread_only: self.unread_only.get(),
            keep: self.selected.get(),
        });
        self.ask(
            move |mailbox| Ok((mailbox.folders()?, mailbox.list(&query)?)),
            move |app, (folders, items)| {
                if app.turn.get() == turn {
                    app.folders.set(folders);
                    app.items.set(items);
                    app.loaded.set(true);
                }
            },
        );
    }

    pub fn go(&self, place: Place) {
        self.query.set(String::new());
        self.unread_only.set(false);
        self.place.set(place);
        self.close();
        self.relist();
    }

    /// The question changed: its answer is read from the top.
    pub fn relist(&self) {
        self.offset.set(0.);
        self.refresh();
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
        let id = self.selected.get_untracked()?;
        self.items.with_untracked(|items| items.iter().position(|item| item.id == id))
    }

    /// The mail open, as the list has it.
    pub fn current(&self) -> Option<Arc<Summary>> {
        let id = self.selected.get()?;
        self.items.with(|items| items.iter().find(|item| item.id == id).cloned())
    }

    fn close(&self) {
        self.selected.set(None);
        self.message.set(None);
    }

    pub fn open(&self, id: &str) {
        if !self.selected.set(Some(id.to_owned())) {
            return;
        }
        self.read(id);
        let (app, id) = (self.clone(), id.to_owned());
        self.tasks.spawn(async move {
            zgx::timer::sleep(READ_AFTER).await;
            let unread = app.runtime.untracked(|| app.current()).is_some_and(|mail| mail.id == id && !mail.seen);
            if unread {
                app.ask(
                    move |mailbox| mailbox.change(&id, Change::Seen(true)),
                    |app, _| {
                        app.refresh();
                        app.tell_server();
                    },
                );
            }
        });
    }

    fn read(&self, id: &str) {
        let id = id.to_owned();
        self.ask(
            move |mailbox| mailbox.read(&id),
            |app, message| {
                if app.selected.with_untracked(|now| now.as_ref() == Some(&message.id)) {
                    app.message.set(Some(Rc::new(message)));
                }
            },
        );
    }

    /// Opens the mail `by` lines further, the first one when none is open.
    pub fn step(&self, by: isize) {
        let last = match self.items.with_untracked(Vec::len) {
            0 => return,
            count => count - 1,
        };
        self.open_at(self.position().map_or(0, |at| at.saturating_add_signed(by).min(last)));
    }

    pub fn open_at(&self, at: usize) {
        let id = self.items.with_untracked(|items| items.get(at).or(items.last()).map(|item| item.id.clone()));
        let Some(id) = id else { return };
        self.open(&id);
        if let (Some(list), Some(at)) = (&*self.list.borrow(), self.position()) {
            list.scroll_to_row(at, RowAlign::Nearest);
        }
    }

    // ------------------------------------------------------------- changes --

    /// Remembers what a change can be taken back to.
    fn remember(&self, before: Before) -> u64 {
        let number = self.changes.get() + 1;
        self.changes.set(number);
        let mut undos = self.undos.borrow_mut();
        if undos.len() == UNDO_MAX {
            undos.remove(0);
        }
        undos.push((number, before));
        number
    }

    /// Takes back the change of this number, unless it already was.
    fn undo(&self, number: u64) {
        let mut undos = self.undos.borrow_mut();
        let Some(at) = undos.iter().position(|(known, _)| *known == number) else { return };
        let (_, before) = undos.remove(at);
        let id = before.id.clone();
        self.ask(
            move |mailbox| mailbox.undo(before),
            move |app, ()| {
                app.refresh();
                app.tell_server();
                app.open(&id);
            },
        );
    }

    pub fn undo_last(&self) {
        let last = self.undos.borrow().last().map(|(number, _)| *number);
        match last {
            Some(number) => self.undo(number),
            None => self.tell("Rien à annuler"),
        }
    }

    pub fn toggle_seen(&self) {
        self.toggle(|mail| Change::Seen(!mail.seen));
    }

    pub fn toggle_star(&self) {
        self.toggle(|mail| Change::Starred(!mail.starred));
    }

    fn toggle(&self, change: impl FnOnce(&Summary) -> Change) {
        let Some(mail) = self.runtime.untracked(|| self.current()) else { return };
        let (id, change) = (mail.id.clone(), change(&mail));
        self.ask(
            move |mailbox| mailbox.change(&id, change),
            |app, before| {
                app.remember(before);
                app.refresh();
                app.tell_server();
            },
        );
    }

    /// Archives the mail open, or brings it back to the inbox when it is
    /// already put away.
    pub fn archive(&self) {
        let Some(mail) = self.runtime.untracked(|| self.current()) else { return };
        match mail.folder {
            Role::Archive | Role::Trash | Role::Spam => self.take(mail, Role::Inbox, "Mail remis en réception"),
            Role::Drafts => self.tell("Un brouillon ne s'archive pas"),
            // Gmail lets no sent mail out but to the trash.
            Role::Sent => self.tell("Un mail envoyé ne s'archive pas"),
            Role::Inbox => self.take(mail, Role::Archive, "Mail archivé"),
        }
    }

    pub fn delete(&self) {
        let Some(mail) = self.runtime.untracked(|| self.current()) else { return };
        match mail.folder {
            Role::Trash => self.tell("Ce mail est déjà dans la corbeille"),
            _ => self.take(mail, Role::Trash, "Mail mis à la corbeille"),
        }
    }

    /// Moves a mail. It leaves the list at once and the next one opens: the
    /// same key again takes the next mail.
    fn take(&self, mail: Arc<Summary>, to: Role, message: &'static str) {
        let leaves = to == Role::Trash || matches!(self.runtime.untracked(|| self.listed()), Place::Folder(_));
        if let (true, Some(at)) = (leaves, self.position()) {
            // An answer on its way still has it.
            self.turn.set(self.turn.get() + 1);
            self.items.update(|items| {
                items.remove(at);
            });
            match self.items.with_untracked(Vec::is_empty) {
                true => self.close(),
                false => self.open_at(at),
            }
        }
        let id = mail.id.clone();
        self.ask_or(
            move |mailbox| mailbox.change(&id, Change::Move(to)),
            move |app, before| {
                let number = app.remember(before);
                app.refresh();
                app.tell_server();
                let undo = with!([app] move || app.undo(number));
                app.toast(Kind::Done, message, None, Some(Rc::new(undo)));
            },
            // It left the list too soon.
            |app, error| {
                app.fail(error);
                app.refresh();
            },
        );
    }

    /// Whether the mailbox has this folder.
    pub fn has(&self, role: Role) -> bool {
        self.folders.with(|folders| folders.iter().any(|folder| folder.role == role))
    }

    // ------------------------------------------------------------- writing --

    pub fn write(&self) {
        self.start_writing("Nouveau mail", None, Draft::default());
    }

    pub fn reply(&self) {
        self.answer(ANSWER, reply::reply);
    }

    pub fn forward(&self) {
        self.answer("Transférer", reply::forward);
    }

    fn answer(&self, title: &'static str, draft: fn(&Message) -> Draft) {
        match self.message.get_untracked() {
            Some(message) if message.folder == Role::Drafts => self.edit_draft(),
            Some(message) => {
                let answers = (title == ANSWER).then(|| message.id.clone());
                self.start_writing(title, None, Draft { answers, ..draft(&message) });
            }
            None => {}
        }
    }

    /// Goes on with the draft open.
    pub fn edit_draft(&self) {
        let Some(message) = self.message.get_untracked().filter(|message| message.folder == Role::Drafts) else {
            return;
        };
        let Message { id, to, subject, body, .. } = (*message).clone();
        self.start_writing("Brouillon", Some(id), Draft { to, subject, body, answers: None });
    }

    fn start_writing(&self, title: &'static str, id: Option<String>, start: Draft) {
        let r = &self.runtime;
        let Draft { to, subject, body, .. } = start.clone();
        let writing = Writing {
            title,
            id,
            start,
            to: r.signal(to),
            subject: r.signal(subject),
            body: r.signal(body),
            problem: r.signal(None),
            leaving: Cell::new(false),
        };
        self.writing.set(Some(Shown(Rc::new(writing))));
    }

    /// Puts the mail aside, among the drafts if anything was typed.
    pub fn stop_writing(&self) {
        let Some(Shown(writing)) = self.writing.get_untracked() else { return };
        self.writing.set(None);
        let draft = writing.draft();
        if draft != writing.start && !draft.is_empty() {
            self.save(&writing, draft, |app| app.tell("Brouillon enregistré"));
        }
    }

    /// Hands the mail over, then asks for it to leave at once.
    pub fn send(&self) {
        let Some(shown) = self.writing.get_untracked() else { return };
        let writing = &shown.0;
        if writing.leaving.replace(true) {
            return;
        }
        writing.problem.set(None);
        let (id, draft) = (writing.id.clone(), writing.draft());
        let still = shown.clone();
        self.ask_or(
            move |mailbox| mailbox.send(id.as_deref(), draft),
            move |app, ()| {
                // Closed meanwhile, another may be open.
                if app.writing.with_untracked(|now| now.as_ref() == Some(&shown)) {
                    app.writing.set(None);
                }
                app.waiting.update(|waiting| *waiting += 1);
                if app.link.get_untracked() == Link::Offline {
                    let about = "Il partira tout seul dès le retour d'internet.".to_owned();
                    app.toast(Kind::Done, "Mail en attente", Some(about), None);
                }
                app.refresh();
                app.exchange(false);
                app.exchange(true);
            },
            move |_, error| {
                still.0.leaving.set(false);
                still.0.problem.set(Some(error.to_string()));
            },
        );
    }

    fn save(&self, writing: &Writing, draft: Draft, then: impl FnOnce(&App) + 'static) {
        let id = writing.id.clone();
        self.ask(
            move |mailbox| mailbox.save_draft(id.as_deref(), draft),
            move |app, id| {
                app.refresh();
                if app.selected.with_untracked(|now| now.as_ref() == Some(&id)) {
                    app.read(&id);
                }
                then(app);
            },
        );
    }

    /// Leaves the mail without saving it, with a way back.
    pub fn drop_writing(&self) {
        let Some(writing) = self.writing.get_untracked() else { return };
        self.writing.set(None);
        if writing.0.draft() != writing.0.start {
            let app = self.clone();
            let back = move || {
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
