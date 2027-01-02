//! The accounts there are, and the passage from one state to the other.
use crate::{
    app::{App, Exits, Peek},
    erase, files,
    layout::Layout,
    preferences::Preferences,
    tasks::Tasks,
};
use mail_data::{Accounts, Error, Mailbox, Service};
use mail_store::{Account, Home, Homes, Signature, Store, commands};
use std::{
    cell::RefCell,
    collections::HashSet,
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

/// What the window shows.
#[derive(Clone)]
pub enum Stage {
    Connect,
    Mails(App),
    /// The app cannot start.
    Stopped(String),
    Erasing,
    /// With why, when something is left.
    Erased(Option<String>),
}

impl PartialEq for Stage {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Connect, Self::Connect) => true,
            (Self::Mails(one), Self::Mails(other)) => std::ptr::eq(&**one, &**other),
            (Self::Stopped(one), Self::Stopped(other)) => one == other,
            (Self::Erasing, Self::Erasing) => true,
            (Self::Erased(one), Self::Erased(other)) => one == other,
            _ => false,
        }
    }
}

pub struct Shared {
    homes: Homes,
    preferences: Rc<Preferences>,
    /// Those connected, in the order of their numbers.
    stores: RefCell<Vec<Arc<Store>>>,
    /// The mails, while an account is being connected too.
    mails: RefCell<Option<App>>,
    runtime: Runtime,
    pub tasks: Tasks,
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
    /// Goes on with the accounts of the last time, if there are any.
    pub fn new(homes: Homes, preferences: Rc<Preferences>, runtime: &Runtime, tasks: &Tasks) -> Result<Self, String> {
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
            homes,
            preferences,
            stores: RefCell::default(),
            mails: RefCell::default(),
        }));
        let (mut failures, mut aside) = (Vec::new(), Vec::new());
        for (home, account) in session.homes.saved() {
            let address = account.address.clone();
            match Store::open(home, account) {
                Ok(store) => {
                    let store = Arc::new(store);
                    aside.extend(store.drafts_aside().map(|name| (address, name)));
                    mail_store::asks::watch(&store);
                    store.listen();
                    session.stores.borrow_mut().push(store);
                }
                Err(error) => failures.push(format!("{address} : {error}")),
            }
        }
        // With all the drafts known, and only then.
        if failures.is_empty() && aside.is_empty() {
            let kept: Vec<_> = session.stores.borrow().iter().flat_map(|store| store.joined()).collect();
            files::sweep(&session.homes.data, &kept);
        }
        let none = session.stores.borrow().is_empty();
        match failures.is_empty() {
            false if none => {
                session.stage.set(Stage::Stopped(failures.join("\n")));
            }
            _ => session.show_mails(),
        }
        // One that does not open leaves the others working.
        if let Some(app) = &*session.mails.borrow() {
            failures.into_iter().for_each(|failure| app.missing(failure));
            aside.into_iter().for_each(|(address, name)| app.lost_drafts(&address, &name));
        }
        Ok(session)
    }

    /// Has the person start from the same account, should they reconnect.
    fn remember(&self, account: &Account) {
        self.service.set(account.service());
        self.password.set(String::new());
        self.address.set(account.address.clone());
    }

    /// Shows the mails of the accounts there are now, or asks for a first one.
    fn show_mails(&self) {
        if let Some(before) = self.mails.take() {
            before.stop();
        }
        if let Err(error) = self.homes.write_agents() {
            self.problem.set(Some(error.to_string()));
        }
        let boxes: Vec<_> = self.stores.borrow().iter().map(|store| store.clone() as Arc<dyn Mailbox>).collect();
        if boxes.is_empty() {
            self.stage.set(Stage::Connect);
            return;
        }
        let [adding, again, leaving, erasing] = [self.clone(), self.clone(), self.clone(), self.clone()];
        let exits = Exits {
            add: Rc::new(move |service| adding.ask_for_another(service)),
            sign_in: Rc::new(move |number| again.sign_in(number)),
            leave: Rc::new(move |number| leaving.leave(number)),
            erase: Rc::new(move || erasing.erase()),
        };
        let data = &self.homes.data;
        let layout = Layout::open(Some(data.join("barre.txt")), &self.runtime);
        let app = Accounts::new(boxes, Some(data.join("bloques.txt"))).map_err(|error| error.to_string()).and_then(
            |accounts| App::new(accounts, layout, self.preferences.clone(), &self.runtime, &self.tasks, exits),
        );
        self.mails.replace(app.as_ref().ok().cloned());
        self.stage.set(app.map_or_else(Stage::Stopped, Stage::Mails));
    }

    /// Whether there are mails to go back to.
    pub fn app(&self) -> Option<App> {
        self.mails.borrow().clone()
    }

    pub fn has_mails(&self) -> bool {
        self.mails.borrow().is_some()
    }

    pub fn back_to_mails(&self) {
        self.choose(None);
        self.password.set(String::new());
        if let Some(app) = self.mails.borrow().clone() {
            self.stage.set(Stage::Mails(app));
        }
    }

    fn ask_for_another(&self, service: Service) {
        self.choose(Some(service));
        self.address.set(String::new());
        self.password.set(String::new());
        self.stage.set(Stage::Connect);
    }

    fn store(&self, number: u32) -> Option<Arc<Store>> {
        self.stores.borrow().iter().find(|store| store.number() == number).cloned()
    }

    fn sign_in(&self, number: u32) {
        let Some(store) = self.store(number) else { return };
        self.problem.set(None);
        self.remember(&store.account());
        self.stage.set(Stage::Connect);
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
        // One already here keeps its place and its mails.
        let typed = address.trim().to_lowercase();
        let known = self.stores.borrow().iter().find(|store| store.account().address == typed).cloned();
        let same = |store: &Arc<Store>| store.service() == Some(service);
        if known.as_ref().is_some_and(|store| !same(store)) {
            self.problem.set(Some("Cette adresse est déjà dans l'appli, avec l'autre service.".into()));
            return;
        }
        self.busy.set(true);
        self.problem.set(None);
        let given_up = Arc::new(AtomicBool::new(false));
        self.given_up.replace(given_up.clone());
        let page = Arc::new(Mutex::new(None));
        self.show(page.clone(), given_up.clone());
        let homes = self.homes.clone();
        self.work(
            move || {
                let open = |url: &str| *page.lock().unwrap() = Some(url.to_owned());
                let connect = |home: &Home| match service {
                    Service::Google => Account::connect_google(home, &address, &password),
                    Service::Microsoft => Account::connect_outlook(home, &address, open, &given_up),
                };
                match known {
                    Some(store) => store.renew(connect).map(|()| store),
                    None => {
                        let home = homes.free();
                        let account = connect(&home)?;
                        Store::open(home, account).map(Arc::new)
                    }
                }
            },
            |session, store| {
                let given_up = session.given_up.borrow().swap(true, Ordering::Relaxed);
                session.page.set(None);
                match store {
                    Ok(store) => {
                        session.password.set(String::new());
                        let mut stores = session.stores.borrow_mut();
                        if !stores.iter().any(|known| known.number() == store.number()) {
                            mail_store::asks::watch(&store);
                            store.listen();
                            stores.push(store);
                            stores.sort_by_key(|store| store.number());
                        }
                        drop(stores);
                        session.show_mails();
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

    fn leave(&self, number: u32) {
        let Some(store) = self.store(number) else { return };
        self.stores.borrow_mut().retain(|store| store.number() != number);
        // The folder of the app is common to all: it would stay.
        let _ = self.preferences.sign(&store.account().address, Signature::default());
        let _ = self.preferences.forget_images_of(&store.account().address);
        // A draft that changed address has its files in both.
        let others: HashSet<_> = self.stores.borrow().iter().flat_map(|store| store.joined()).collect();
        self.busy.set(true);
        self.choose(None);
        self.address.set(String::new());
        self.password.set(String::new());
        self.show_mails();
        self.work(
            move || {
                let mut joined = store.joined();
                joined.retain(|file| !others.contains(file));
                files::leave(&joined);
                store.forget()
            },
            |session, outcome| {
                let outcome = outcome.and_then(|()| session.homes.write_agents());
                if let Err(error) = outcome {
                    let why = format!("Tout n'a pas pu être retiré de ce PC. {error}");
                    match &*session.mails.borrow() {
                        Some(app) => app.missing(why),
                        None => drop(session.problem.set(Some(why))),
                    }
                }
            },
        );
    }

    /// Takes everything off this computer, and can be asked again if something
    /// was left. No mails come back after: the person closes the app.
    pub fn erase(&self) {
        // Its last window closed, the app ends.
        self.preferences.background.set(false);
        self.mails.take();
        self.stage.set(Stage::Erasing);
        let (stores, homes) = (self.stores.take(), self.homes.clone());
        self.work(
            move || {
                // Frees their files. What they could not erase is seen below.
                stores.iter().for_each(|store| drop(store.forget()));
                drop(stores);
                homes.erase()?;
                commands::remove_skill()?;
                erase::outside()
            },
            |session, outcome| {
                session.stage.set(Stage::Erased(outcome.err().map(|error| error.to_string())));
            },
        );
    }

    /// Ends the app, once nothing is left to do.
    pub fn quit(&self) {
        let quit = self.preferences.quit.borrow().clone();
        if let Some(quit) = quit {
            quit();
        }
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
