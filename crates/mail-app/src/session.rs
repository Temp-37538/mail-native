//! Whether there is an account, and the passage from one state to the other.
use crate::app::{App, Exits, Peek};
use mail_data::{Error, Mailbox};
use mail_store::{Account, Home, Store};
use std::{
    cell::RefCell,
    ops::Deref,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use zgx::{
    background::BackgroundPool,
    reactive::{Runtime, Signal},
};
use zgx_desktop::TaskSpawner;

/// Who keeps the mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Google,
    Microsoft,
}

/// What the window shows.
#[derive(Clone)]
pub enum Stage {
    Connect,
    Mails(App),
    /// The app cannot start.
    Stopped(String),
}

impl PartialEq for Stage {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Connect, Self::Connect) => true,
            (Self::Mails(one), Self::Mails(other)) => std::ptr::eq(&**one, &**other),
            (Self::Stopped(one), Self::Stopped(other)) => one == other,
            _ => false,
        }
    }
}

pub struct Shared {
    home: Home,
    runtime: Runtime,
    pub tasks: TaskSpawner,
    worker: BackgroundPool,
    pub stage: Signal<Stage>,
    pub busy: Signal<bool>,
    /// The one chosen. Both need the address first.
    pub service: Signal<Option<Service>>,
    pub address: Signal<String>,
    /// The app password of a Gmail mailbox, until it is in the vault.
    pub password: Signal<String>,
    /// The page where it waits for the person's answer.
    pub page: Signal<Option<String>>,
    given_up: RefCell<Arc<AtomicBool>>,
    pub problem: Signal<Option<String>>,
}

#[derive(Clone)]
pub struct Session(Rc<Shared>);

impl Deref for Session {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl Session {
    /// Goes on with the account of the last time, if there is one.
    pub fn new(home: Home, runtime: &Runtime, tasks: &TaskSpawner) -> Result<Self, String> {
        let r = runtime;
        let session = Self(Rc::new(Shared {
            runtime: r.clone(),
            tasks: tasks.clone(),
            worker: BackgroundPool::new(1, 4).map_err(|error| error.to_string())?,
            stage: r.signal(Stage::Connect),
            busy: r.signal(false),
            service: r.signal(None),
            address: r.signal(String::new()),
            password: r.signal(String::new()),
            page: r.signal(None),
            given_up: RefCell::default(),
            problem: r.signal(None),
            home,
        }));
        if let Some(account) = Account::saved(&session.home) {
            session.remember(&account);
            session.open(Store::open(session.home.clone(), account));
        }
        Ok(session)
    }

    /// Has the person start from the same account, should they reconnect.
    fn remember(&self, account: &Account) {
        self.service.set(match () {
            () if account.is_outlook() => Some(Service::Microsoft),
            () if account.is_gmail() => Some(Service::Google),
            () => None,
        });
        self.password.set(String::new());
        self.address.set(account.address.clone());
    }

    fn open(&self, store: Result<Store, Error>) {
        let app = store.map_err(|error| error.to_string()).and_then(|store| {
            let store = Arc::new(store);
            let (again, session, leaving) = (self.clone(), self.clone(), store.clone());
            let exits = Exits {
                sign_in: Rc::new(move || {
                    again.stage.set(Stage::Connect);
                }),
                leave: Rc::new(move || session.leave(leaving.clone())),
            };
            App::new(store as Arc<dyn Mailbox>, &self.runtime, &self.tasks, exits)
        });
        self.stage.set(app.map_or_else(Stage::Stopped, Stage::Mails));
    }

    /// Goes to the choice of a service, or to what the one chosen needs.
    pub fn choose(&self, service: Option<Service>) {
        self.problem.set(None);
        self.service.set(service);
    }

    /// Opens the mailbox of the person: Google takes the password they gave,
    /// Microsoft has them accept on its page.
    pub fn connect(&self, service: Service) {
        if self.busy.get_untracked() {
            return;
        }
        self.service.set(Some(service));
        let (address, password) = (self.address.get_untracked(), self.password.get_untracked());
        self.busy.set(true);
        self.problem.set(None);
        let given_up = Arc::new(AtomicBool::new(false));
        self.given_up.replace(given_up.clone());
        let page = Arc::new(Mutex::new(None));
        self.show(page.clone(), given_up.clone());
        let home = self.home.clone();
        self.work(
            move || {
                let open = |url: &str| *page.lock().unwrap() = Some(url.to_owned());
                let account = match service {
                    Service::Google => Account::connect_google(&home, &address, &password)?,
                    Service::Microsoft => Account::connect_outlook(&home, &address, open, &given_up)?,
                };
                Ok((account.clone(), Store::open(home, account)?))
            },
            |session, store| {
                let given_up = session.given_up.borrow().swap(true, Ordering::Relaxed);
                session.page.set(None);
                match store {
                    Ok((account, store)) => {
                        session.remember(&account);
                        session.open(Ok(store));
                    }
                    Err(_) if given_up => {}
                    Err(error) => {
                        session.problem.set(Some(error.to_string()));
                    }
                }
            },
        );
    }

    /// Opens the page of the service as soon as it is known.
    fn show(&self, page: Arc<Mutex<Option<String>>>, over: Arc<AtomicBool>) {
        let session = self.clone();
        self.tasks.spawn(async move {
            while !over.load(Ordering::Relaxed) {
                if let Some(url) = page.lock().unwrap().take() {
                    session.page.set(Some(url));
                    return session.open_page();
                }
                zgx::timer::sleep(Duration::from_millis(50)).await;
            }
        });
    }

    pub fn open_page(&self) {
        if let Some(url) = self.page.get_untracked() {
            self.visit(url);
        }
    }

    pub fn visit(&self, url: impl Into<String>) {
        let url = url.into();
        let session = self.clone();
        self.tasks.spawn(async move {
            if zgx_desktop::open_url(url).await.is_err() {
                session.problem.set(Some("Ton navigateur ne s'est pas ouvert.".into()));
            }
        });
    }

    pub fn give_up(&self) {
        self.given_up.borrow().store(true, Ordering::Relaxed);
    }

    fn leave(&self, store: Arc<Store>) {
        self.busy.set(true);
        self.choose(None);
        self.address.set(String::new());
        self.password.set(String::new());
        self.stage.set(Stage::Connect);
        self.work(
            move || store.forget(),
            |session, outcome| {
                if let Err(error) = outcome {
                    session.problem.set(Some(format!("Tout n'a pas pu être retiré de ce PC. {error}")));
                }
            },
        );
    }

    fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&Self, Result<T, Error>) + 'static,
    ) {
        let (session, job) = (self.clone(), self.worker.spawn(work));
        self.tasks.spawn(async move {
            let unexpected = || Err(Error::Storage("Erreur inattendue.".into()));
            let outcome = match job {
                Ok(job) => job.await.unwrap_or_else(|_| unexpected()),
                Err(_) => unexpected(),
            };
            session.busy.set(false);
            then(&session, outcome);
        });
    }
}
