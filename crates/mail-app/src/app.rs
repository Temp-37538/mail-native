//! What the screens share: the mailbox, what is listed, the mail open.
use crate::{
    reply,
    toaster::{Kind, Toast, Toasts},
};
use mail_data::{Before, Change, Draft, Error, Folder, Mailbox, Message, Person, Place, Query, Role, Summary};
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
use zgx_desktop::{TaskSpawner, WindowContext};

/// Clones the named handles for a closure to own.
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

/// How long a mail stays open before it counts as read: those the arrows only
/// pass by do not.
const READ_AFTER: Duration = Duration::from_millis(600);
/// How many changes can be taken back.
const UNDO_MAX: usize = 50;

/// A mail being written.
pub struct Writing {
    pub title: &'static str,
    /// The draft it is saved over.
    id: Option<String>,
    start: Draft,
    pub to: Signal<String>,
    pub subject: Signal<String>,
    pub body: Signal<String>,
}

impl Writing {
    fn draft(&self) -> Draft {
        let [to, subject, body] = [&self.to, &self.subject, &self.body].map(Peek::get_untracked);
        Draft { to, subject, body }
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
    pub toasts: Toasts,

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
    pub fn new(mailbox: Arc<dyn Mailbox>, cx: &WindowContext) -> Result<Self, String> {
        let r = &cx.ui.runtime;
        let app = Self(Rc::new(Shared {
            owner: mailbox.owner(),
            worker: BackgroundPool::new(1, 256).map_err(|error| error.to_string())?,
            runtime: r.clone(),
            tasks: cx.tasks.clone(),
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
            toasts: Toasts::new(r),
            undos: RefCell::default(),
            changes: Cell::new(0),
            list: RefCell::default(),
            search: RefCell::default(),
            mailbox,
        }));
        app.refresh();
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
        let (app, mailbox) = (self.clone(), self.mailbox.clone());
        let job = self.worker.spawn(move || work(&*mailbox));
        self.tasks.spawn(async move {
            let answer = match job {
                Ok(job) => job.await.map_err(|_| "Erreur inattendue.".to_owned()),
                Err(_) => Err("Trop de demandes à la fois.".to_owned()),
            };
            match answer.and_then(|answer| answer.map_err(|error| error.to_string())) {
                Ok(value) => then(&app, value),
                Err(error) => app.toast(Kind::Failed, "L'action a échoué", Some(error), None),
            }
        });
    }

    fn toast(&self, kind: Kind, title: &str, about: Option<String>, undo: Option<Rc<dyn Fn()>>) {
        let stays = Duration::from_secs(if kind == Kind::Failed { 10 } else { 5 });
        self.toasts.show(self, Toast { kind, title: title.to_owned(), about, undo, stays });
    }

    fn tell(&self, message: &str) {
        self.toast(Kind::Done, message, None, None);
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
                app.ask(move |mailbox| mailbox.change(&id, Change::Seen(true)), |app, _| app.refresh());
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
            },
        );
    }

    /// Archives the mail open, or brings it back to the inbox when it is
    /// already put away.
    pub fn archive(&self) {
        let Some(mail) = self.runtime.untracked(|| self.current()) else { return };
        match mail.folder {
            Role::Archive | Role::Trash => self.take(mail, Role::Inbox, "Mail remis en réception"),
            Role::Drafts => self.tell("Un brouillon ne s'archive pas"),
            Role::Inbox | Role::Sent => self.take(mail, Role::Archive, "Mail archivé"),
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
        self.ask(
            move |mailbox| mailbox.change(&id, Change::Move(to)),
            move |app, before| {
                let number = app.remember(before);
                app.refresh();
                let undo = with!([app] move || app.undo(number));
                app.toast(Kind::Done, message, None, Some(Rc::new(undo)));
            },
        );
    }

    // ------------------------------------------------------------- writing --

    pub fn write(&self) {
        self.start_writing("Nouveau mail", None, Draft::default());
    }

    pub fn reply(&self) {
        self.answer("Répondre", reply::reply);
    }

    pub fn forward(&self) {
        self.answer("Transférer", reply::forward);
    }

    fn answer(&self, title: &'static str, draft: fn(&Message) -> Draft) {
        match self.message.get_untracked() {
            Some(message) if message.folder == Role::Drafts => self.edit_draft(),
            Some(message) => self.start_writing(title, None, draft(&message)),
            None => {}
        }
    }

    /// Goes on with the draft open.
    pub fn edit_draft(&self) {
        let Some(message) = self.message.get_untracked().filter(|message| message.folder == Role::Drafts) else {
            return;
        };
        let Message { id, to, subject, body, .. } = (*message).clone();
        self.start_writing("Brouillon", Some(id), Draft { to, subject, body });
    }

    fn start_writing(&self, title: &'static str, id: Option<String>, start: Draft) {
        let r = &self.runtime;
        let Draft { to, subject, body } = start.clone();
        let writing = Writing { title, id, start, to: r.signal(to), subject: r.signal(subject), body: r.signal(body) };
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

    /// Nothing is sent from here: the mail joins the drafts.
    pub fn send(&self) {
        let Some(Shown(writing)) = self.writing.get_untracked() else { return };
        let draft = writing.draft();
        if !draft.to.contains('@') {
            let about = "Écris une adresse dans le champ « À ».".to_owned();
            return self.toast(Kind::Failed, "Il manque le destinataire", Some(about), None);
        }
        self.writing.set(None);
        self.save(&writing, draft, |app| {
            let about = "C'est une maquette. Le mail est gardé dans les brouillons.".to_owned();
            app.toast(Kind::Done, "Rien n'a été envoyé", Some(about), None);
        });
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
