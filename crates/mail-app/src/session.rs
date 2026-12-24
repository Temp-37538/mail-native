//! Whether there is an account, and the passage from one state to the other.
use crate::app::{App, Peek};
use mail_data::{Error, Mailbox};
use mail_store::{Account, Home, Store};
use std::{ops::Deref, rc::Rc, sync::Arc};
use zgx::{
    background::BackgroundPool,
    reactive::{Runtime, Signal},
};
use zgx_desktop::TaskSpawner;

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
    pub address: Signal<String>,
    pub key: Signal<String>,
    pub busy: Signal<bool>,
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
            address: r.signal(String::new()),
            key: r.signal(String::new()),
            busy: r.signal(false),
            problem: r.signal(None),
            home,
        }));
        if let Some(account) = Account::saved(&session.home) {
            session.open(Store::open(session.home.clone(), account));
        }
        Ok(session)
    }

    fn open(&self, store: Result<Store, Error>) {
        let app = store.map_err(|error| error.to_string()).and_then(|store| {
            let store = Arc::new(store);
            let (session, leaving) = (self.clone(), store.clone());
            let leave = Rc::new(move || session.leave(leaving.clone()));
            App::new(store as Arc<dyn Mailbox>, &self.runtime, &self.tasks, leave)
        });
        self.stage.set(app.map_or_else(Stage::Stopped, Stage::Mails));
    }

    pub fn connect(&self) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.problem.set(None);
        let (home, address, key) = (self.home.clone(), self.address.get_untracked(), self.key.get_untracked());
        self.work(
            move || {
                let account = Account::connect(&home, &address, &key)?;
                Store::open(home, account)
            },
            |session, store| match store {
                Ok(store) => {
                    // In the vault now, and nowhere else.
                    session.key.set(String::new());
                    session.open(Ok(store));
                }
                Err(error) => {
                    session.problem.set(Some(error.to_string()));
                }
            },
        );
    }

    fn leave(&self, store: Arc<Store>) {
        self.busy.set(true);
        self.problem.set(None);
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
