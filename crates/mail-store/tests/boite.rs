//! The whole way over a mailbox: a fake one of this computer, or a real one
//! kept for tests. It writes to that address alone, and moves only the mails
//! it sent. Nothing printed names the address: the logs are public.
//!
//! Asked for by name, with these variables: `MAIL_OUTILS` (the folder of the
//! programs), `MAIL_ESSAI_ADRESSE`, `MAIL_ESSAI_CLE`, and `MAIL_SERVEURS` for
//! servers other than those the address is known for. `MAIL_GOOGLE`, the folder
//! of `outils/faux-google`, stands for the last two, and so does
//! `MAIL_MICROSOFT`, the one of `outils/faux-microsoft`.
use mail_data::{
    Accounts, Bold, Change, Draft, Error, Exchange, Folder, Found, Joined, Mailbox, Place, Query, Role, Search, Summary,
};
use mail_store::{
    Account, Home, Homes, Period, Right, Rights, Sending, Store, Tools,
    asks::{self, Ask, Named, Sorting, Written},
    commands,
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    env::{consts::EXE_SUFFIX, temp_dir, var},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{scope, sleep, spawn},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Its folder and its key leave with it.
struct Trial {
    home: Home,
    store: Store,
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = Account::forget(&self.home);
        let _ = fs::remove_dir_all(&self.home.data);
    }
}

fn home(name: &str) -> Home {
    let tools = PathBuf::from(var("MAIL_OUTILS").expect("MAIL_OUTILS"));
    let program = |name: &str| tools.join(format!("{name}{EXE_SUFFIX}"));
    #[cfg(windows)]
    let vault = vec![program("coffre").to_string_lossy().into_owned()];
    #[cfg(not(windows))]
    let vault = mail_store::vault::command();
    let tools = Tools {
        neverest: program("neverest"),
        himalaya: program("himalaya"),
        ortie: program("ortie"),
        carillon: program("carillon"),
        microsoft: tools.join("microsoft.toml"),
        vault,
    };
    // Not the number of the process: Windows soon gives it again, and a folder
    // left behind would then be found with its mails.
    static RUN: LazyLock<u128> = LazyLock::new(|| UNIX_EPOCH.elapsed().unwrap().as_nanos());
    Home { data: temp_dir().join(format!("mail-store-{name}-{}", *RUN)), tools, number: 1 }
}

/// The app password of the fake Gmail, as Google shows them.
const GMAIL: &str = "abcd efgh ijkl mnop";

/// The fake Microsoft accepts at once: a browser would only follow it.
fn accept(page: &str) {
    let page = page.to_owned();
    spawn(move || {
        // Ortie may not listen yet.
        let follow = ["-s", "-L", "--retry", "20", "--retry-connrefused", "--retry-delay", "1", &page];
        Command::new("curl").args(follow).output().unwrap();
    });
}

fn open(name: &str) -> Trial {
    open_in(home(name))
}

fn open_in(home: Home) -> Trial {
    let account = connect(&home);
    Trial { store: Store::open(home.clone(), account).expect("opened"), home }
}

fn connect(home: &Home) -> Account {
    let given_up = AtomicBool::new(false);
    let account = if var("MAIL_GOOGLE").is_ok() {
        Account::connect_google(home, &var("MAIL_ESSAI_ADRESSE").unwrap(), GMAIL)
    } else if var("MAIL_MICROSOFT").is_ok() {
        Account::connect_outlook(home, &var("MAIL_ESSAI_ADRESSE").unwrap(), accept, &given_up)
    } else {
        Account::connect(home, &var("MAIL_ESSAI_ADRESSE").unwrap(), &var("MAIL_ESSAI_CLE").unwrap())
    };
    let account = account.expect("connected");
    assert_eq!(Account::saved(home).as_ref(), Some(&account));
    account
}

impl Trial {
    fn list(&self, place: Place, text: &str) -> Vec<Arc<Summary>> {
        self.store
            .list(&Query {
                place,
                search: Some(Search::new(text)),
                unread_only: false,
                keep: None,
                blocked: Arc::default(),
            })
            .expect("listed")
    }

    fn find(&self, role: Role, subject: &str) -> Option<Arc<Summary>> {
        self.list(Place::Folder(role), "").into_iter().find(|mail| mail.subject == subject)
    }

    /// Exchanges until the mail is there.
    fn wait_for(&self, role: Role, subject: &str) -> Arc<Summary> {
        let start = Instant::now();
        loop {
            self.store.exchange(true).expect("exchanged");
            if let Some(mail) = self.find(role, subject) {
                return mail;
            }
            if start.elapsed() > Duration::from_secs(180) {
                self.tell_missing(role, subject);
                panic!("un mail n'arrive pas dans {role:?}");
            }
            sleep(Duration::from_secs(3));
        }
    }

    /// Whose fault it is. AgentMail lists some mails minutes late over IMAP:
    /// a new reception does not have them either.
    fn tell_missing(&self, role: Role, subject: &str) {
        // Its key leaves with it, not the one of this mailbox.
        let there = open_in(Home { number: 9, ..home("temoin") });
        there.store.exchange(true).expect("exchanged");
        for (name, trial) in [("ici", self), ("réception neuve", &there)] {
            let count = trial.list(Place::Folder(role), "").len();
            let held = fs::read_to_string(trial.home.data.join("journal-reste.txt")).unwrap_or_default();
            println!("{name} : {count} mails, le mail y est : {}, reste : {held}", trial.find(role, subject).is_some());
        }
    }

    /// Has Himalaya do it on the fake server, as another computer would.
    fn on_the_server(&self, words: &[&str]) {
        let known = fs::read_to_string(self.home.data.join("neverest.toml")).unwrap();
        let is_access = |line: &&str| {
            line.starts_with("imap.") && !["imap.collection", "imap.item"].iter().any(|key| line.starts_with(key))
        };
        let imap: Vec<_> = known.lines().filter(is_access).collect();
        let config = self.home.data.join("essai.toml");
        fs::write(&config, format!("[accounts.a]\ndefault = true\n{}\n", imap.join("\n"))).unwrap();
        let told = Command::new(&self.home.tools.himalaya).arg("-c").arg(&config).args(words).status();
        assert!(told.unwrap().success());
    }

    fn send(&self, draft: Draft) {
        self.store.send(None, draft).expect("queued");
        assert!(self.list(Place::Folder(Role::Drafts), "").is_empty(), "un mail qui part n'est plus un brouillon");
        let exchange = self.store.exchange(false).expect("sent");
        assert_eq!((exchange.sent, exchange.waiting, exchange.refused), (1, 0, Vec::new()));
    }
}

/// GreenMail starts with an inbox alone.
#[test]
#[ignore = "il faut le faux serveur"]
fn creates_folders_on_the_fake_server() {
    let (address, key) = (var("MAIL_ESSAI_ADRESSE").unwrap(), var("MAIL_ESSAI_CLE").unwrap());
    let servers = var("MAIL_SERVEURS").expect("jamais sur une vraie boîte");
    let home = home("dossiers");
    fs::create_dir_all(&home.data).unwrap();
    let config = home.data.join("serveur.toml");
    let imap = servers.split(' ').next().unwrap();
    let text = format!(
        "[accounts.a]\ndefault = true\nimap.server = \"{imap}\"\n\
         imap.sasl.login.username = \"{address}\"\nimap.sasl.login.password.raw = \"{key}\"\n"
    );
    fs::write(&config, text).unwrap();
    for folder in ["Sent", "Archive", "Trash", "Spam"] {
        let made = Command::new(&home.tools.himalaya).args(["mailbox", "create", folder, "-c"]).arg(&config).status();
        assert!(made.unwrap().success());
    }
    fs::remove_dir_all(home.data).unwrap();
}

#[test]
#[ignore = "il faut une boîte mail"]
fn a_mailbox_from_end_to_end() {
    let address = var("MAIL_ESSAI_ADRESSE").unwrap();
    if var("MAIL_SERVEURS").is_ok() {
        let home = home("refus");
        assert_eq!(Account::connect(&home, &address, "fausse"), Err(Error::SignIn));
        assert_eq!(Account::saved(&home), None);
        fs::remove_dir_all(home.data).unwrap();
    }
    let here = open("ici");
    assert!(here.list(Place::Everywhere, "").is_empty(), "rien avant la première réception");
    let start = Instant::now();
    here.store.exchange(true).expect("received");
    println!("Première réception : {:.1} s", start.elapsed().as_secs_f32());
    let folders = here.store.folders(&Default::default()).unwrap();
    println!("Dossiers : {:?}", folders.iter().map(|folder| folder.role).collect::<Vec<_>>());

    // Written, sent, received, found, read.
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let subject = format!("Essai de la fenêtre {stamp}");
    let word = format!("mot{stamp}");
    let body = format!("Bonjour,\n\nVoilà un « essai » avec {word} dedans.");
    here.send(Draft { to: address.clone(), subject: subject.clone(), body: body.clone(), ..Draft::default() });
    let start = Instant::now();
    let mail = here.wait_for(Role::Inbox, &subject);
    println!("Mail reçu {:.0} s après l'envoi", start.elapsed().as_secs_f32());
    println!("Arrivé déjà lu : {}", mail.seen);
    assert!(mail.from.address == address, "un autre expéditeur");
    assert!(mail.preview.starts_with("Bonjour, Voilà un « essai »"), "aperçu : {}", mail.preview);
    // AgentMail signs what it sends.
    assert!(here.store.read(&mail.id.local).unwrap().body.starts_with(&body));
    let found = |text: &str| here.list(Place::Everywhere, text).iter().filter(|found| found.subject == subject).count();
    assert_eq!((found(&word), found(&word[..8]), found("fenetre essai"), found("zzzz")), (1, 1, 1, 0));

    // Answered.
    let answer = format!("Re: {subject}");
    let draft = Draft {
        to: address,
        subject: answer.clone(),
        body: "Bien reçu.".into(),
        answers: Some(mail.id.clone()),
        ..Draft::default()
    };
    here.send(draft);
    here.wait_for(Role::Inbox, &answer);
    println!("Copie dans les envoyés : {}", here.find(Role::Sent, &subject).is_some());

    // Changed here, and so on the server: another computer sees it.
    here.store.change(&mail.id.local, Change::Seen(true)).unwrap();
    here.store.change(&mail.id.local, Change::Starred(true)).unwrap();
    let before = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    assert!(here.find(Role::Inbox, &subject).is_none() && here.find(Role::Trash, &subject).is_some());
    here.store.undo(before).unwrap();
    let back = here.find(Role::Inbox, &subject).expect("revenu");
    assert_eq!((&back.id, back.seen, back.starred), (&mail.id, true, true));
    here.store.exchange(true).unwrap();
    let there = open("ailleurs");
    let seen = there.wait_for(Role::Inbox, &subject);
    assert!(seen.seen && seen.starred, "lu et suivi sur le serveur");

    // Taken back once the server knows, too.
    let before = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Inbox, &subject).is_some_and(|mail| mail.seen && mail.starred));

    for subject in [&subject, &answer] {
        let mail = here.find(Role::Inbox, subject).unwrap();
        here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    }
    here.store.exchange(true).unwrap();
    let held = fs::read_to_string(here.home.data.join("journal-reste.txt")).unwrap();
    if held.contains("SEARCH criterion not supported: HEADER") {
        // AgentMail: Neverest finds there what it moves by its Message-ID.
        assert!(here.store.exchange(true).unwrap().held > 0, "le refus se dit");
        println!("Ce serveur ne sait pas chercher un mail à déplacer : la corbeille n'y est pas essayée");
        return;
    }
    assert_eq!(held, "");
    there.wait_for(Role::Trash, &subject);
    // It may take one more exchange, never the mail staying for good.
    for exchanges in 0.. {
        let left = [&subject, &answer].map(|subject| there.find(Role::Inbox, subject).is_some());
        if left == [false; 2] {
            println!("Partis de la réception après {exchanges} échange(s) de plus");
            break;
        }
        assert!(exchanges < 3, "encore dans la réception (le mail, sa réponse) : {left:?}");
        there.store.exchange(true).unwrap();
    }
    println!("Lu, suivi, mis à la corbeille : vu aussi depuis un autre ordinateur");
}

/// The window does not ask: the server tells.
#[test]
#[ignore = "il faut un faux serveur"]
fn hears_of_a_mail_as_it_comes() {
    let here = open("ecoute");
    let store = &here.store;
    let within = |most: u64, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(most), "rien en {most} s");
            sleep(Duration::from_millis(20));
        }
        start.elapsed()
    };
    store.exchange(true).expect("received");
    sleep(Duration::from_secs(1));
    assert!(!store.is_listening() && !store.is_wanted(), "un agent n'écoute pas");

    store.listen();
    store.exchange(true).expect("received");
    println!("À l'écoute en {:.1} s", within(20, &|| store.is_listening()).as_secs_f32());
    // What came before it listened is asked for once, then nothing.
    within(5, &|| store.is_wanted());
    store.exchange(true).expect("received");
    sleep(Duration::from_secs(3));
    store.is_wanted();
    sleep(Duration::from_secs(3));
    assert!(!store.is_wanted(), "rien n'est arrivé");

    let subject = format!("Écoute {}", UNIX_EPOCH.elapsed().unwrap().as_secs());
    let to = var("MAIL_ESSAI_ADRESSE").unwrap();
    here.send(Draft { to, subject: subject.clone(), body: "Bonjour".into(), ..Draft::default() });
    println!("Prévenu {:.2} s après l'envoi", within(10, &|| store.is_wanted()).as_secs_f32());
    store.exchange(true).expect("received");
    assert!(here.find(Role::Inbox, &subject).is_some());

    // The access given again, it listens again.
    store.renew(|home| Ok(connect(home))).expect("renewed");
    assert!(!store.is_listening());
    store.exchange(true).expect("received");
    within(20, &|| store.is_listening());
    store.forget().expect("forgotten");
    assert!(!store.is_listening());
}

#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_is_connected_refused_and_left() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let address = var("MAIL_ESSAI_ADRESSE").unwrap();
    let nobody = home("refus-gmail");
    for (password, why) in [("MonMotDePasse1", "16 lettres"), ("abcd efgh ijkl mnoz", "Google refuse")] {
        let refused = Account::connect_google(&nobody, &address, password);
        assert!(matches!(&refused, Err(Error::Refused(said)) if said.contains(why)), "{refused:?}");
        assert_eq!(Account::saved(&nobody), None);
        assert_eq!(mail_store::vault::read("compte-1").unwrap(), None);
    }
    fs::remove_dir_all(nobody.data).unwrap();

    let here = open("gmail");
    here.store.exchange(true).expect("received");
    let roles: Vec<_> = here.store.folders(&Default::default()).unwrap().iter().map(|folder| folder.role).collect();
    for role in [Role::Inbox, Role::Sent, Role::Archive, Role::Spam, Role::Trash] {
        assert!(roles.contains(&role), "{role:?} manque");
    }
    let mail = here.find(Role::Inbox, "Votre relevé de décembre est disponible").expect("reçu");
    let body = here.store.read(&mail.id.local).unwrap().body;
    assert!(here.find(Role::Inbox, "Bien trop ancien").is_none(), "plus de 90 jours");
    assert!(body.contains("Votre relevé du mois de décembre est disponible."), "{body}");
    let before = here.store.change(&mail.id.local, Change::Move(Role::Archive)).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Archive, &mail.subject).is_some() && here.find(Role::Inbox, &mail.subject).is_none());
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Inbox, &mail.subject).is_some());

    here.store.forget().unwrap();
    assert_eq!(Account::saved(&here.home), None);
    // Its folder may be the one of another account: it writes nothing more there.
    assert!(here.store.save_draft(None, Draft { subject: "Trop tard".into(), ..Draft::default() }).is_err());
    assert!(!here.home.data.join("brouillons.json").exists() && !here.home.data.join("mails").exists());
    assert_eq!(mail_store::vault::read("compte-1").unwrap(), None);
}

/// The labels are folders too, those made or removed later as well, and an
/// account connected before they were received finds them by itself.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_labels_are_folders_of_their_own() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let home = home("libelles");
    let account = connect(&home);
    let file = home.data.join("compte.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let left_out = saved["access"]["gmail"].as_object_mut().unwrap().remove("left_out").unwrap();
    assert_eq!(left_out.as_array().unwrap().len(), 4, "{left_out}");
    fs::write(&file, saved.to_string()).unwrap();
    let before = Account::saved(&home).expect("un compte d'avant se lit");
    assert!(before.lacks_labels() && !account.lacks_labels());
    let here = Trial { store: Store::open(home.clone(), before).unwrap(), home };
    here.store.exchange(true).expect("received");
    let own = || {
        let folders = here.store.folders(&Default::default()).unwrap().into_iter();
        let mut own: Vec<_> = folders
            .filter_map(|folder| if let Role::Own(name) = folder.role { Some((name, folder.unread)) } else { None })
            .collect();
        own.sort_unstable();
        own
    };
    let first = [("Famille", 0), ("Maison", 0), ("Maison/Reçus", 1), ("Projets/2026", 0)];
    assert_eq!(own(), first, "ni « Tous les messages », ni « Suivis », ni « Important »");
    assert!(Account::saved(&here.home).is_some_and(|account| !account.lacks_labels()), "retenu");
    assert!(here.find(Role::own("Maison/Reçus"), "Votre facture de novembre").is_some());

    // In a label and in the inbox: listed once, deleted from both, back in both.
    let subject = "Cours d'arabe : leçon 4";
    let count = |place| here.list(place, "").iter().filter(|mail| mail.subject == subject).count();
    let places = [Role::own("Famille"), Role::Inbox, Role::Trash].map(Place::Folder);
    let counts = || places.map(count);
    assert_eq!((counts(), count(Place::Everywhere), count(Place::Starred)), ([1, 1, 0], 1, 1));
    let mail = here.find(Role::own("Famille"), subject).unwrap();
    for role in [Role::Inbox, Role::Archive] {
        let refused = here.store.change(&mail.id.local, Change::Move(role));
        assert!(matches!(refused, Err(Error::Refused(_))), "le libellé serait perdu");
    }
    let taken_back = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    assert_eq!(counts(), [0, 0, 1], "aussitôt");
    assert_eq!(here.store.exchange(true).unwrap().held, 0);
    assert_eq!(counts(), [0, 0, 1], "et après l'échange");
    here.store.undo(taken_back).unwrap();
    here.store.exchange(true).unwrap();
    assert_eq!(counts(), [1, 1, 0]);

    // Out of a label alone.
    let mail = here.find(Role::own("Maison"), "Devis de la cuisine").unwrap();
    let taken_back = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::own("Maison"), &mail.subject).is_none() && here.find(Role::Trash, &mail.subject).is_some());
    here.store.undo(taken_back).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::own("Maison"), &mail.subject).is_some() && here.find(Role::Trash, &mail.subject).is_none());

    // Made and removed in Gmail.
    let ask = |what: &str| {
        here.on_the_server(&["mailbox", what, "Voyages"]);
        here.store.exchange(true).unwrap();
        own().iter().any(|(name, _)| *name == "Voyages")
    };
    assert!(ask("create"));
    assert!(!ask("delete"));
    assert_eq!(own(), first);
}

/// Neverest is not called when Gmail says that nothing changed, and all that is
/// changed elsewhere is seen at the next exchange.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_is_read_again_only_when_it_changed() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let (here, there) = (open("veille"), open("veille-ailleurs"));
    let config = here.home.data.join("neverest.toml");
    let whole = fs::read_to_string(&config).unwrap();
    // Whether an exchange goes well without Neverest.
    let is_spared = || {
        fs::write(&config, "rien").unwrap();
        let exchange = here.store.exchange(true);
        fs::write(&config, &whole).unwrap();
        exchange.is_ok_and(|exchange| exchange == Exchange::default())
    };
    let shown = |trial: &Trial| {
        let folders = trial.store.folders(&Default::default()).unwrap().into_iter();
        let mut shown: Vec<_> = folders
            .map(|Folder { role, total, unread }| {
                let mails = trial.list(Place::Folder(role), "").into_iter();
                let mails = mails.map(|mail| (mail.subject.clone(), mail.date, mail.seen, mail.starred, mail.attached));
                let mut mails: Vec<_> = mails.collect();
                mails.sort_unstable();
                (format!("{role:?}"), total, unread, mails)
            })
            .collect();
        shown.sort_unstable();
        shown
    };
    // One exchange is enough, and it shows what a new reception does. In a folder
    // of its own: Windows keeps files of the last one, which was still open.
    let count = Cell::new(0);
    let check = |what: &str| {
        here.store.exchange(true).unwrap();
        count.set(count.get() + 1);
        let new = open_in(Home { number: 9, ..home(&format!("veille-neuve-{}", count.get())) });
        if let Err(error) = new.store.exchange(true) {
            panic!("{what} : {error:?}, {:?}", fs::read_to_string(new.home.data.join("journal-echange.txt")));
        }
        assert_eq!(shown(&here), shown(&new), "{what}");
        here.store.exchange(true).unwrap();
        assert!(is_spared(), "{what} : rien d'autre n'a changé");
    };
    assert!(!is_spared(), "la première réception est entière");
    check("première réception");

    let subject = "Veille";
    let me = var("MAIL_ESSAI_ADRESSE").unwrap();
    there.store.exchange(true).unwrap();
    there.send(Draft { to: me.clone(), subject: subject.into(), body: "x".into(), ..Draft::default() });
    check("nouveau mail");
    let mail = here.find(Role::Inbox, subject).expect("reçu");
    assert!(here.store.read(&mail.id.local).unwrap().body.starts_with('x'));

    let change = |from: Role, change: Change| {
        let mail = there.wait_for(from, subject);
        there.store.change(&mail.id.local, change).unwrap();
        there.store.exchange(true).unwrap();
    };
    change(Role::Inbox, Change::Seen(true));
    check("lu ailleurs");
    change(Role::Inbox, Change::Starred(true));
    check("suivi ailleurs");
    change(Role::Inbox, Change::Move(Role::Archive));
    check("archivé ailleurs");
    assert!(here.find(Role::Archive, subject).is_some_and(|mail| mail.seen && mail.starred));
    change(Role::Archive, Change::Move(Role::Inbox));
    // A folder just emptied is believed the second time, see `Store::receive`.
    here.store.exchange(true).unwrap();
    check("remis ailleurs");

    // What Neverest never does, asked of Gmail directly.
    let direct = other_device(&here.home);
    let ask = |commands: &str| {
        let mut himalaya = Command::new(&here.home.tools.himalaya);
        let told = himalaya.args(["imap", "raw", "--json", "-c"]).arg(&direct).args(["--", commands]).output().unwrap();
        assert!(told.status.success(), "{commands}");
        String::from_utf8(told.stdout).unwrap()
    };
    let found = ask(&format!(r#"a SELECT INBOX\r\nb UID SEARCH HEADER Subject "{subject}""#));
    let found = found.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).find(|l| l["kind"] == "SEARCH");
    let uid = found.unwrap()["text"].as_str().unwrap().trim().to_owned();
    ask(&format!(r"a SELECT INBOX\r\nb UID STORE {uid} +FLAGS (\Deleted)\r\nc UID EXPUNGE {uid}"));
    check("effacé ailleurs");
    assert!(here.find(Role::Inbox, subject).is_none());
    ask("a CREATE Voyages");
    check("libellé créé ailleurs");
    ask("a DELETE Voyages");
    check("libellé effacé ailleurs");

    // Changed here: Neverest has to tell Gmail.
    let mail = here.find(Role::Inbox, "Clés du local").expect("là");
    for seen in [!mail.seen, mail.seen] {
        here.store.change(&mail.id.local, Change::Seen(seen)).unwrap();
        assert!(!is_spared(), "un changement attend");
        check("lu ici");
    }
    // Another period brings other mails, and the marks do not say it.
    for days in [30, 90] {
        Period::ALL.into_iter().find(|one| one.limit() == Some(days)).unwrap().keep(&here.home.data).unwrap();
        here.store.exchange(true).unwrap();
        here.store.exchange(true).unwrap();
        assert!(is_spared());
    }
    check("période changée");
}

/// What another device connects to the fake Gmail with.
fn other_device(home: &Home) -> PathBuf {
    let network = fs::read_to_string(PathBuf::from(var("MAIL_GOOGLE").unwrap()).join("reseau.toml")).unwrap();
    let imap: String =
        network.lines().filter(|line| line.starts_with("imap.")).map(|line| format!("{line}\n")).collect();
    let config = home.data.join("essai.toml");
    let (address, key) = (var("MAIL_ESSAI_ADRESSE").unwrap(), GMAIL.replace(' ', ""));
    let text = format!(
        "[accounts.a]\ndefault = true\n{imap}imap.sasl.plain.username = \"{address}\"\n\
         imap.sasl.plain.password.raw = \"{key}\"\n"
    );
    fs::write(&config, text).unwrap();
    config
}

/// Does something in the fake Gmail as another device would. Answers what it says.
fn elsewhere(home: &Home, arguments: &[&str]) -> Value {
    let config = other_device(home);
    let told =
        Command::new(&home.tools.himalaya).args(arguments).arg("--json").arg("-c").arg(&config).output().unwrap();
    assert!(told.status.success(), "{arguments:?}");
    serde_json::from_slice(&told.stdout).unwrap()
}

/// A mail read or starred here is so in Gmail without a reception, whatever its
/// age, and what is then changed elsewhere is received, never undone.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_learns_the_flags_at_once() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let home = home("drapeaux");
    let account = connect(&home);
    let one_year = Period::ALL.into_iter().find(|period| period.name() == "1 an").unwrap();
    one_year.keep(&home.data).unwrap();
    Rights::open(&home.data).set(&account.address, Right::Sort, true).unwrap();
    let open = || Store::open(home.clone(), account.clone()).unwrap();
    let find = |store: &Store, role, subject: &str| {
        let list = store.list(&everywhere(Place::Folder(role))).unwrap();
        list.into_iter().find(|mail| mail.subject == subject)
    };
    let state = |store: &Store, role, subject: &str| find(store, role, subject).map(|mail| (mail.seen, mail.starred));
    let store = open();
    while store.exchange(true).expect("received").goes_on {}
    let old = "Bien trop ancien";
    let mail = find(&store, Role::Inbox, old).unwrap();
    assert_eq!((mail.seen, mail.starred), (true, false));
    let (seq, folder) = mail.id.local.split_once('@').unwrap();
    // Its number in Gmail, which has one for each folder.
    let number = |mail: &Summary| {
        let (seq, folder) = mail.id.local.split_once('@').unwrap();
        let base = rusqlite::Connection::open(home.data.join("mails").join("pimdir.db")).unwrap();
        let ask = "SELECT handle FROM bindings JOIN items ON items.id = item WHERE seq = ? AND items.collection = ?";
        base.query_row(ask, [seq, folder], |row| row.get::<_, String>(0)).unwrap()
    };
    let uid = number(&mail);
    let flag = |uid: &str, action: &str, flag: &str| {
        let told = elsewhere(&home, &["imap", "store", "--action", action, "-f", flag, uid]);
        told["messages"][0]["flags"].to_string()
    };
    // Taking off a flag it does not have only tells the others.
    let there = |uid: &str| {
        let flags = flag(uid, "remove", "Rien");
        (flags.contains("Seen"), flags.contains("Flagged"))
    };
    // The old mails are looked at each hour, after the recent ones: this makes
    // it one.
    let look_back = |store: &Store| {
        store.exchange(true).unwrap();
        let file = home.data.join("periode.json");
        let mut reached: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        reached["looked"] = 0.into();
        fs::write(file, reached.to_string()).unwrap();
        assert_eq!(store.exchange(true).unwrap().held, 0);
    };

    // By an agent, the window closed: there at once, and nothing was received.
    drop(store);
    let received = home.data.join("recu.txt");
    let sort = |action| {
        fs::remove_file(&received).unwrap();
        let mail = Named { mailbox: folder.into(), message_id: seq.into() };
        asks::ask(&home, &account, Ask::Sort { mail, action }).unwrap()
    };
    let told = sort(Sorting::Star);
    assert!(!told.contains("pas encore pris"), "{told}");
    assert_eq!((there(&uid), received.exists()), ((true, true), false));
    // Taken off on a phone before the next reception: not put back.
    flag(&uid, "remove", "\\Flagged");
    let store = open();
    look_back(&store);
    assert_eq!((state(&store, Role::Inbox, old), there(&uid)), (Some((true, false)), (true, false)));

    // Another flag of the same mail changed on a phone first: both are kept.
    flag(&uid, "add", "\\Flagged");
    store.change(&mail.id.local, Change::Seen(false)).unwrap();
    store.exchange(true).unwrap();
    assert_eq!(there(&uid), (false, true));
    look_back(&store);
    assert_eq!((state(&store, Role::Inbox, old), there(&uid)), (Some((false, true)), (false, true)));

    // Changed and taken back at once.
    let before = store.change(&mail.id.local, Change::Seen(true)).unwrap();
    store.undo(before).unwrap();
    store.exchange(true).unwrap();
    assert_eq!((state(&store, Role::Inbox, old), there(&uid)), (Some((false, true)), (false, true)));

    // In a label too: both its places say the same, without looking back.
    let labelled = "Cours d'arabe : leçon 4";
    let twice = || [Role::Inbox, Role::own("Famille")].map(|role| state(&store, role, labelled).unwrap());
    let one = find(&store, Role::own("Famille"), labelled).unwrap();
    let inbox = number(&find(&store, Role::Inbox, labelled).unwrap());
    assert_eq!(twice(), [(true, true); 2]);
    store.change(&one.id.local, Change::Starred(false)).unwrap();
    store.exchange(true).unwrap();
    assert_eq!(twice(), [(true, false); 2]);
    store.change(&one.id.local, Change::Starred(true)).unwrap();
    store.exchange(true).unwrap();
    assert_eq!((twice(), there(&inbox)), ([(true, true); 2], (true, true)));

    // Without internet, the agent says that it waits. It leaves later.
    drop(store);
    let network = PathBuf::from(var("MAIL_GOOGLE").unwrap()).join("reseau.toml");
    let online = fs::read_to_string(&network).unwrap();
    let offline = online.lines().map(|line| match line.starts_with("imap.server") {
        true => "imap.server = \"imaps://localhost:9\"",
        false => line,
    });
    fs::write(&network, offline.collect::<Vec<_>>().join("\n")).unwrap();
    let told = sort(Sorting::Unstar);
    fs::write(&network, online).unwrap();
    assert!(told.contains("ne l'a pas encore pris"), "{told}");
    let store = open();
    store.exchange(true).unwrap();
    assert_eq!((state(&store, Role::Inbox, old), there(&uid)), (Some((false, false)), (false, false)));

    // Moved on a phone meanwhile: Gmail no longer has it here, and says nothing.
    elsewhere(&home, &["imap", "move", &uid, "Maison"]);
    store.change(&mail.id.local, Change::Starred(true)).unwrap();
    assert_eq!(store.exchange(true).unwrap().held, 0);
    assert_eq!(state(&store, Role::Inbox, old), None);
    let moved = find(&store, Role::own("Maison"), old).unwrap();

    // As it was, for the other tests.
    elsewhere(&home, &["imap", "move", "-m", "Maison", &number(&moved), "INBOX"]);
    look_back(&store);
    let uid = number(&find(&store, Role::Inbox, old).unwrap());
    flag(&uid, "add", "\\Seen");
    flag(&uid, "remove", "\\Flagged");
    drop(Trial { store, home });
}

/// The folders of Gmail change names with its language: « Tous les messages »
/// arrives under a name not known yet, and is left out from then on.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_changes_language() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let home = home("langue");
    connect(&home);
    let file = home.data.join("compte.json");
    let read = || serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
    let left_out = || read()["access"]["gmail"]["left_out"].clone();
    let (now, before) = (left_out(), json!(["[Gmail]/All Mail"]));
    let mut saved = read();
    saved["access"]["gmail"]["left_out"] = before.clone();
    fs::write(&file, saved.to_string()).unwrap();
    let account = Account::saved(&home).unwrap();
    let here = Trial { store: Store::open(home.clone(), account).unwrap(), home };
    for known in [&before, &now, &now] {
        here.store.exchange(true).unwrap();
        assert_eq!(left_out(), *known);
        let folders = here.store.folders(&Default::default()).unwrap();
        let own = folders.iter().filter(|folder| matches!(folder.role, Role::Own(_))).count();
        assert_eq!(own, 4, "aucun de ceux de Gmail ne se montre");
    }
}

/// The person and an agent may send at the same moment.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_mails_sent_together_keep_each_their_text() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("ensemble");
    here.store.exchange(true).expect("received");
    let subjects = [1, 2, 3, 4, 5, 6].map(|number| format!("Ensemble {number}"));
    let body = |subject: &str| format!("{subject}, et pas un autre.\n").repeat(200);
    std::thread::scope(|scope| {
        for subject in &subjects {
            let draft = Draft {
                to: "ami@bien.example".into(),
                subject: subject.clone(),
                body: body(subject),
                ..Draft::default()
            };
            scope.spawn(|| here.store.send(None, draft).expect("queued"));
        }
    });
    assert_eq!(here.store.exchange(false).unwrap().sent, subjects.len());
    for subject in &subjects {
        let mail = here.wait_for(Role::Sent, subject);
        assert_eq!(here.store.read(&mail.id.local).unwrap().body.trim(), body(subject).trim());
    }
    let left = fs::read_dir(&here.home.data).unwrap().filter_map(|file| file.unwrap().file_name().into_string().ok());
    assert_eq!(left.filter(|name| name.starts_with("envoi-")).count(), 0, "aucun texte ne reste");
}

/// The disk refuses the drafts just as a mail enters the queue: told as not
/// sent, it does not leave, and sent again it leaves once.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_a_mail_told_as_not_sent_does_not_leave() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("refus-du-disque");
    here.store.exchange(true).expect("received");
    let subject = "Une seule fois";
    let draft = Draft { to: "ami@bien.example".into(), subject: subject.into(), body: "x".into(), ..Draft::default() };
    let saved = here.store.save_draft(None, draft.clone()).unwrap();
    // Written under this name first.
    let obstacle = here.home.data.join("brouillons.partiel");
    let sent = std::thread::scope(|scope| {
        let sending = scope.spawn(|| here.store.send(Some(&saved), draft.clone()));
        let composing = || {
            let mut files = fs::read_dir(&here.home.data).unwrap().flatten();
            files.any(|file| file.file_name().to_string_lossy().starts_with("envoi-"))
        };
        while !composing() {
            assert!(!sending.is_finished(), "trop tard pour cet essai");
        }
        fs::create_dir(&obstacle).unwrap();
        sending.join().unwrap()
    });
    assert!(sent.is_err(), "c'est dit");
    fs::remove_dir(obstacle).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().sent, 0);
    assert!(here.find(Role::Drafts, subject).is_some() && here.find(Role::Sent, subject).is_none());

    here.store.send(Some(&saved), draft).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().sent, 1);
    here.wait_for(Role::Sent, subject);
    let count = |role| here.list(Place::Folder(role), "").iter().filter(|mail| mail.subject == subject).count();
    assert_eq!([Role::Sent, Role::Drafts].map(count), [1, 0]);
}

/// The one in hidden copy gets the mail, and no one can read it there.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_sends_copies() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("copies");
    here.store.exchange(true).expect("received");
    let me = var("MAIL_ESSAI_ADRESSE").unwrap();
    let draft = Draft {
        to: "ami@bien.example".into(),
        cc: "Zoé <zoe@bien.example>, max@bien.example".into(),
        bcc: me.clone(),
        subject: "En copie".into(),
        body: format!("Bonjour,\n\n{}Il reste un pamplemousse.", "Une phrase de plus. ".repeat(40)),
        answers: None,
        ..Draft::default()
    };
    let saved = here.store.save_draft(None, draft.clone()).unwrap();
    let kept = here.store.read(&saved).unwrap();
    assert_eq!((&kept.cc, &kept.bcc), (&draft.cc, &draft.bcc));
    here.store.send(Some(&saved), draft).unwrap();
    // The fake Gmail puts in the inbox what is sent to this address: only the
    // hidden copy is.
    for role in [Role::Inbox, Role::Sent] {
        let mail = here.wait_for(role, "En copie");
        let mail = here.store.read(&mail.id.local).unwrap();
        assert_eq!((&*mail.to, &*mail.cc), ("ami@bien.example", "zoe@bien.example, max@bien.example"));
        assert_eq!(mail.bcc, "");
        assert_eq!(mail.went_to, ["ami@bien.example"]);
        assert_eq!(mail.copied_to, ["zoe@bien.example", "max@bien.example"]);
    }
    // Found by its people, its subject or its text, which then shows where.
    let find = |typed: &str| {
        let query = Query { search: Some(Search::new(typed)), ..everywhere(Place::Everywhere) };
        let found = here.store.find(&query).unwrap().into_iter();
        found.filter(|(_, mail)| mail.subject == "En copie").map(|(found, mail)| (found, mail.id.local.clone())).next()
    };
    assert_eq!(find("copie").unwrap().0, Found::Subject);
    let (found, id) = find("pamplemou").unwrap();
    let passage = here.store.passage(&id, &["pamplemou".into()]).unwrap().unwrap();
    assert!(found == Found::Text && passage.contains("pamplemousse"), "{passage}");
    assert!(find("à:zoe@bien objet:copie pamplemousse").is_some() && find("de:zoe").is_none());
    let query = Query { search: Some(Search::new("pj:")), ..everywhere(Place::Everywhere) };
    let all = here.store.list(&query).unwrap();
    assert!(!all.is_empty() && all.iter().all(|mail| mail.attached));
    let file = here.store.read(&all[0].id.local).unwrap().attachments[0].name.clone();
    let named = format!("pj:{}", file.split(['.', ' ', '-']).next().unwrap());
    let query = Query { search: Some(Search::new(&named)), ..query };
    let found = here.store.list(&query).unwrap();
    assert!(found.contains(&all[0]), "{named}");
}

/// The mail answered may be gone when the answer, kept as a draft, leaves.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_an_answer_taken_up_again_follows_its_conversation() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("reprise");
    here.store.exchange(true).expect("received");
    let me = var("MAIL_ESSAI_ADRESSE").unwrap();
    here.send(Draft { to: me.clone(), subject: "À suivre".into(), body: "Alors ?".into(), ..Draft::default() });
    let mail = here.wait_for(Role::Inbox, "À suivre");
    let answers = Some(mail.id.clone());
    let draft = Draft { to: me, subject: "Re: À suivre".into(), body: "Oui".into(), answers, ..Draft::default() };
    let saved = here.store.save_draft(None, draft.clone()).unwrap();
    assert_eq!(here.store.read(&saved).unwrap().answers, draft.answers);
    here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();

    here.store.send(Some(&saved), Draft { body: "Oui, bien sûr".into(), ..draft }).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().waiting, 0);
    here.wait_for(Role::Sent, "Re: À suivre");
    let sent = received(&here.home.data.join("mails").join("objects")).into_iter();
    let sent: Vec<_> = sent.filter(|mail| mail.contains("Oui, bien s")).collect();
    assert!(!sent.is_empty() && sent.iter().all(|mail| mail.contains("In-Reply-To: <")), "{sent:?}");
}

/// They arrive as they were, whatever they hold.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_sends_files() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("joints");
    here.store.exchange(true).expect("received");
    let me = var("MAIL_ESSAI_ADRESSE").unwrap();
    let folder = here.home.data.join("à joindre");
    fs::create_dir_all(&folder).unwrap();
    let every: Vec<u8> = (0..=255).cycle().take(3_000_000).collect();
    let all = [("Plan é, n° 1.pdf", every), ("lignes.txt", b"a\nb\r\nc\r".to_vec()), ("vide", Vec::new())];
    let files: Vec<_> = all
        .iter()
        .map(|(name, bytes)| {
            let path = folder.join(name);
            fs::write(&path, bytes).unwrap();
            Joined { name: (*name).into(), bytes: bytes.len() as u64, path }
        })
        .collect();
    let draft = Draft { to: me, subject: "Avec des fichiers".into(), body: "Voilà".into(), files, ..Draft::default() };
    let saved = here.store.save_draft(None, draft.clone()).unwrap();
    assert!(here.find(Role::Drafts, "Avec des fichiers").unwrap().attached);
    assert_eq!(here.store.read(&saved).unwrap().files, draft.files);
    assert_eq!(here.store.attachment(&saved, 1).unwrap(), all[1].1);

    // Too heavy, or gone, it stays a draft and says why.
    let mut heavy = draft.clone();
    heavy.files[0].bytes = 26_000_000;
    let mut gone = draft.clone();
    gone.files[2].path = folder.join("parti");
    for (wrong, why) in [(heavy, "25 Mo"), (gone, "vide")] {
        assert!(here.store.send(Some(&saved), wrong).unwrap_err().to_string().contains(why));
    }

    here.store.send(Some(&saved), draft).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().waiting, 0);
    let mail = here.wait_for(Role::Inbox, "Avec des fichiers");
    let read = here.store.read(&mail.id.local).unwrap();
    assert!(read.body.starts_with("Voilà"), "{}", read.body);
    for (at, (name, bytes)) in all.iter().enumerate() {
        assert_eq!(read.attachments[at].name, *name);
        assert!(here.store.attachment(&mail.id.local, at).unwrap() == *bytes, "{name} a changé");
    }
}

/// Bold and lists go as a page, beside the text, with files too.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_sends_a_layout() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("mis-en-page");
    here.store.exchange(true).expect("received");
    let me = var("MAIL_ESSAI_ADRESSE").unwrap();
    let path = here.home.data.join("plan.txt");
    fs::write(&path, "plan").unwrap();
    let body = "Un été\n\n• lait\n• pain\n\n--\nZoé";
    let bold = Bold::of(Some(3..8), body);
    for (subject, files) in [
        ("Mis en page", Vec::new()),
        ("Mis en page, avec un fichier", vec![Joined { name: "plan.txt".into(), bytes: 4, path }]),
    ] {
        let draft = Draft {
            to: me.clone(),
            subject: subject.into(),
            body: body.into(),
            files,
            bold: bold.clone(),
            ..Draft::default()
        };
        let saved = here.store.save_draft(None, draft.clone()).unwrap();
        assert_eq!(here.store.read(&saved).unwrap().bold, bold);
        here.store.send(Some(&saved), draft.clone()).unwrap();
        assert_eq!(here.store.exchange(true).unwrap().waiting, 0);
        let mail = here.wait_for(Role::Inbox, subject);
        let read = here.store.read(&mail.id.local).unwrap();
        assert_eq!(read.body, body);
        let page = &read.page.expect("a page").html;
        assert!(page.contains("Un <b>été</b>") && page.contains("<li>lait</li>"), "{page}");
        assert_eq!(read.attachments.len(), draft.files.len());
        if !draft.files.is_empty() {
            assert_eq!(here.store.attachment(&mail.id.local, 0).unwrap(), b"plan");
        }
    }
}

/// The mails kept in a folder, as they came.
fn received(folder: &Path) -> Vec<String> {
    let mut mails = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => mails.extend(received(&path)),
            false => mails.push(String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned()),
        }
    }
    mails
}

/// Gmail keeps one copy of a mail: what leaves its trash must stay the same.
#[test]
#[ignore = "il faut le faux Gmail"]
fn gmail_gives_back_what_was_deleted() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("corbeille");
    here.store.exchange(true).expect("received");
    let sent = "Envoyé puis repris";
    here.send(Draft { to: "ami@bien.example".into(), subject: sent.into(), body: "x".into(), ..Draft::default() });
    here.wait_for(Role::Sent, sent);
    let there = open("corbeille-ailleurs");
    let check = |role: Role, subject: &str| {
        for _ in 0..2 {
            here.store.exchange(true).unwrap();
            there.store.exchange(true).unwrap();
        }
        for trial in [&here, &there] {
            assert!(trial.find(role, subject).is_some(), "{subject} n'est pas dans {role:?}");
            assert!(trial.find(Role::Trash, subject).is_none(), "{subject} est encore dans la corbeille");
        }
    };
    let trash = |role: Role, subject: &str| {
        let mail = here.find(role, subject).expect("là");
        let before = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
        here.store.exchange(true).unwrap();
        before
    };
    let received = "Clés du local";
    // Taken back, from each folder it can be deleted from.
    here.store.undo(trash(Role::Inbox, received)).unwrap();
    check(Role::Inbox, received);
    here.store.undo(trash(Role::Sent, sent)).unwrap();
    check(Role::Sent, sent);
    let mail = here.find(Role::Inbox, received).unwrap();
    here.store.change(&mail.id.local, Change::Move(Role::Archive)).unwrap();
    here.store.exchange(true).unwrap();
    here.store.undo(trash(Role::Archive, received)).unwrap();
    check(Role::Archive, received);

    // Brought back from the trash itself, and that taken back too.
    trash(Role::Archive, received);
    let mail = here.find(Role::Trash, received).unwrap();
    let before = here.store.change(&mail.id.local, Change::Move(Role::Inbox)).unwrap();
    assert!(here.find(Role::Inbox, received).is_some(), "se voit aussitôt");
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    let mail = here.find(Role::Trash, received).expect("de nouveau supprimé");
    here.store.change(&mail.id.local, Change::Move(Role::Inbox)).unwrap();
    check(Role::Inbox, received);

    // Without internet: deleted, tried, taken back.
    let network = PathBuf::from(var("MAIL_GOOGLE").unwrap()).join("reseau.toml");
    let online = fs::read_to_string(&network).unwrap();
    let offline: Vec<_> = online
        .lines()
        .map(|l| if l.starts_with("imap.server") { "imap.server = \"imaps://localhost:9\"" } else { l })
        .collect();
    let mail = here.find(Role::Inbox, received).unwrap();
    let before = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    fs::write(&network, offline.join("\n")).unwrap();
    assert!(here.store.exchange(true).is_err(), "hors ligne");
    here.store.undo(before).unwrap();
    fs::write(&network, online).unwrap();
    check(Role::Inbox, received);
}

#[test]
#[ignore = "il faut le faux Microsoft"]
fn outlook_says_when_it_may_not_be_read_or_sent_from() {
    var("MAIL_MICROSOFT").expect("jamais sur un vrai compte");
    let connect = |home: &Home, address: &str| Account::connect_outlook(home, address, accept, &AtomicBool::new(false));
    let nobody = home("ferme");
    assert!(matches!(connect(&nobody, "moi"), Err(Error::Refused(why)) if why.contains("complète")));
    let closed = connect(&nobody, "ferme@boite.example");
    assert!(matches!(&closed, Err(Error::Refused(why)) if why.contains("IMAP")), "{closed:?}");
    assert_eq!(Account::saved(&nobody), None);
    fs::remove_dir_all(nobody.data).unwrap();

    // It is read, and what it cannot send is a draft again.
    let home = home("neuf");
    let account = connect(&home, "neuf@boite.example").expect("connected");
    assert!(account.blocked);
    let here = Trial { store: Store::open(home.clone(), account).expect("opened"), home };
    assert!(here.store.exchange(true).expect("received").blocked);
    let mail = here.find(Role::Inbox, "Compte rendu de lundi").expect("reçu");
    here.store.change(&mail.id.local, Change::Move(Role::Archive)).unwrap();
    let draft = |subject: &str| Draft {
        to: "a@b.example".into(),
        subject: subject.into(),
        body: "Bonjour".into(),
        ..Draft::default()
    };
    for (whole, subject) in [(false, "Un"), (true, "Deux")] {
        here.store.send(None, draft(subject)).expect("queued");
        let exchange = here.store.exchange(whole).expect("exchanged");
        assert_eq!((exchange.sent, exchange.waiting, exchange.refused), (0, 0, vec![subject.to_owned()]));
        assert!(exchange.blocked && here.find(Role::Drafts, subject).is_some());
    }
    let after = here.store.exchange(true).expect("nothing left to send");
    assert_eq!((after.sent, after.waiting, after.held, after.refused), (0, 0, 0, Vec::new()));
    assert!(here.find(Role::Archive, "Compte rendu de lundi").is_some());

    here.store.forget().unwrap();
    assert_eq!(mail_store::vault::read("compte-1").unwrap(), None);
}

#[test]
#[ignore = "il faut le faux Microsoft"]
fn outlook_folders_are_there_too() {
    var("MAIL_MICROSOFT").expect("jamais sur un vrai compte");
    let here = open("dossiers-outlook");
    here.store.exchange(true).expect("received");
    let folders = here.store.folders(&Default::default()).unwrap().into_iter();
    let mut own: Vec<_> =
        folders.filter_map(|folder| if let Role::Own(name) = folder.role { Some(name) } else { None }).collect();
    own.sort_unstable();
    assert_eq!(own, ["Factures", "Projets", "Projets/Atelier"], "sans ceux d'Outlook, vides");
    let (folder, subject) = (Role::own("Projets/Atelier"), "Planches de chêne : livraison");
    let mail = here.find(folder, subject).expect("reçu");
    assert!(here.store.read(&mail.id.local).unwrap().body.contains("Vos planches partent lundi."));
    let before = here.store.change(&mail.id.local, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(folder, subject).is_none() && here.find(Role::Trash, subject).is_some());
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(folder, subject).is_some() && here.find(Role::Trash, subject).is_none());
}

/// A draft begun on a phone keeps the names of those it goes to.
#[test]
#[ignore = "il faut le faux Microsoft"]
fn outlook_drafts_of_elsewhere_go_to_an_address() {
    var("MAIL_MICROSOFT").expect("jamais sur un vrai compte");
    let here = open("brouillon-ailleurs");
    let subject = "Commencé sur le téléphone";
    let date = chrono::Utc::now().to_rfc2822();
    let written = format!(
        "Date: {date}\r\nTo: \"Ami, du club\" <ami@bien.example>, zoe@bien.example\r\n\
         Message-ID: <telephone@bien.example>\r\n\
         Subject: =?utf-8?q?Commenc=C3=A9_sur_le_t=C3=A9l=C3=A9phone?=\r\n\r\nBonjour\r\n"
    );
    let file = here.home.data.join("telephone.eml");
    fs::write(&file, written).unwrap();
    here.on_the_server(&["message", "add", "-m", "Drafts", "-f", "draft", file.to_str().unwrap()]);
    let draft = here.wait_for(Role::Drafts, subject);
    assert_eq!(draft.to, "Ami, du club, zoe@bien.example", "la liste montre les noms");
    let to = here.store.read(&draft.id.local).unwrap().to;
    assert_eq!(to, "ami@bien.example, zoe@bien.example", "le mail va aux adresses");
    // The next trials find no draft.
    here.store.change(&draft.id.local, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Drafts, subject).is_none());
}

/// Both at once, each with its access, its mails and what it sends.
#[test]
#[ignore = "il faut le faux Gmail et le faux Microsoft"]
fn two_accounts_live_side_by_side() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    var("MAIL_MICROSOFT").expect("jamais sur un vrai compte");
    let Home { data, tools, .. } = home("deux");
    let homes = Homes { data: data.clone(), tools };
    let (gmail, outlook) = ("moi@boite.example", "pro@boite.example");
    let goes_on = AtomicBool::new(false);
    let first = homes.free();
    let account = Account::connect_outlook(&first, outlook, accept, &goes_on).expect("connected");
    let one = Arc::new(Store::open(first, account).expect("opened"));
    let second = homes.free();
    assert!(Account::connect_google(&second, gmail, "abcd efgh ijkl mnoz").is_err());
    assert_eq!((homes.saved().len(), homes.free().number), (1, 2), "un refus ne laisse rien");
    let account = Account::connect_google(&second, gmail, GMAIL).expect("connected");
    let two = Arc::new(Store::open(second, account).expect("opened"));
    let boxes = [&one, &two].map(|store| store.clone() as Arc<dyn Mailbox>);
    let accounts = Accounts::new(boxes.into(), None).unwrap();
    let exchange = || {
        std::thread::scope(|scope| {
            let all = [1, 2].map(|number| {
                scope.spawn({
                    let accounts = &accounts;
                    move || accounts.of(number).unwrap().exchange(true).expect("exchanged")
                })
            });
            all.map(|one| one.join().unwrap())
        })
    };
    exchange();
    let list = |only: Option<u32>, role: Role| {
        let place = Place::Folder(role);
        let query = Query { place, search: None, unread_only: false, keep: None, blocked: Arc::default() };
        let look = accounts.look(only, query);
        assert_eq!(look.problem, None);
        look.items
    };
    let inbox = list(None, Role::Inbox);
    assert!([1, 2].iter().all(|number| inbox.iter().any(|mail| mail.id.account == *number)));
    assert_eq!(inbox.len(), list(Some(1), Role::Inbox).len() + list(Some(2), Role::Inbox).len());

    // An answer leaves from the address that has the mail.
    for (number, address) in [(1, outlook), (2, gmail)] {
        let mail = list(Some(number), Role::Inbox)[0].clone();
        let subject = format!("Re: {}", mail.subject);
        let (to, body) = ("a@b.example".to_owned(), "Merci".to_owned());
        let draft = Draft { to, subject: subject.clone(), body, answers: Some(mail.id.clone()), ..Draft::default() };
        accounts.send(None, mail.id.account, draft).unwrap();
        assert_eq!(accounts.of(number).unwrap().exchange(false).unwrap().sent, 1);
        exchange();
        let sent = list(None, Role::Sent).into_iter().filter(|mail| mail.subject == subject).collect::<Vec<_>>();
        assert_eq!(
            sent.iter().map(|mail| (mail.id.account, &*mail.from.address)).collect::<Vec<_>>(),
            [(number, address)]
        );
    }

    // A password mistyped later breaks nothing.
    let wrong = two.renew(|home| Account::connect_google(home, gmail, "abcd efgh ijkl mnoz"));
    assert!(matches!(wrong, Err(Error::Refused(_))));
    two.exchange(true).expect("l'accès d'avant marche encore");
    two.renew(|home| Account::connect_google(home, gmail, GMAIL)).unwrap();

    // Agents read both, by their addresses, with the window closed.
    homes.write_agents().unwrap();
    for address in [outlook, gmail] {
        let read = Command::new(&homes.tools.himalaya)
            .args(["envelope", "list", "-m", "inbox", "-a", address, "-c"])
            .arg(data.join("himalaya-comptes.toml"))
            .output()
            .unwrap();
        assert!(read.status.success() && !read.stdout.is_empty(), "{}", String::from_utf8_lossy(&read.stderr));
    }

    // And through the app, all at once.
    let ask = |name: &str, arguments: Value| {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let mut output = Vec::new();
        mail_store::agents::serve(|| Ok(homes.clone()), format!("{call}\n").as_bytes(), &mut output).unwrap();
        let answer: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        serde_json::from_str::<Value>(answer["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let found = ask("mail_search", json!({"query": "bonjour"}));
    for (at, address) in [outlook, gmail].into_iter().enumerate() {
        let account = &found["accounts"][at];
        assert_eq!(account["account"], address);
        let hit = &account["hits"][0];
        let wanted = json!({"account": address, "mailbox": hit["mailboxes"][0], "message-id": hit["id"]});
        assert_eq!(ask("message_read", wanted)["subject"], hit["subject"]);
    }

    // A mail that another program sends waits for the person, as a draft.
    let queued = Command::new(&homes.tools.himalaya)
        .args(["message", "compose", "--to", "a@b.example", "--subject", "Sans accord", "--body", "Voici", "--send"])
        .args(["--save", "sent", "-a", gmail, "-c"])
        .arg(homes.agents_config())
        .status()
        .unwrap();
    assert!(queued.success());
    exchange();
    assert!(list(Some(2), Role::Sent).iter().all(|mail| mail.subject != "Sans accord"));
    let draft = list(Some(2), Role::Drafts).into_iter().find(|mail| mail.subject == "Sans accord").expect("a draft");
    assert_eq!((&*draft.to, &*draft.preview), ("a@b.example", "Voici"));

    // One leaves, the other keeps all it had.
    let kept = list(Some(2), Role::Inbox).len();
    accounts.save_draft(None, 2, Draft { subject: "Gardé".into(), ..Draft::default() }).unwrap();
    one.forget().unwrap();
    assert_eq!(homes.saved().iter().map(|(home, _)| home.number).collect::<Vec<_>>(), [2]);
    let account = homes.saved().remove(0);
    drop((accounts, two));
    let again = Store::open(account.0, account.1).unwrap();
    again.exchange(true).expect("exchanged");
    let query = |role| Query {
        place: Place::Folder(role),
        search: None,
        unread_only: false,
        keep: None,
        blocked: Arc::default(),
    };
    assert_eq!(again.list(&query(Role::Inbox)).unwrap().len(), kept);
    assert!(again.list(&query(Role::Drafts)).unwrap().iter().any(|draft| draft.subject == "Gardé"));
    again.forget().unwrap();
    drop(again);
    fs::remove_dir_all(data).unwrap();
}

/// An agent changes what the person allowed and nothing else, window open or
/// closed.
#[test]
#[ignore = "il faut le faux Gmail ou le faux Microsoft"]
fn agents_change_only_what_is_allowed() {
    let home = home("droits");
    let account = connect(&home);
    let store = Arc::new(Store::open(home.clone(), account.clone()).unwrap());
    store.exchange(true).expect("exchanged");
    asks::watch(&store);
    let list = |place| store.list(&everywhere(place)).unwrap();
    let address = account.address.clone();
    let allow = |right, on| Rights::open(&home.data).set(&address, right, on).unwrap();
    let written =
        |subject: &str| Written { to: address.clone(), subject: subject.into(), body: "Voici".into(), answers: None };
    let mail = list(Place::Folder(Role::Inbox))[0].clone();
    let (seq, mailbox) = mail.id.local.split_once('@').unwrap();
    let named = || Named { mailbox: mailbox.into(), message_id: seq.into() };
    let star = |action| Ask::Sort { mail: named(), action };
    let asks = |name: &str| [Ask::Draft(written(name)), Ask::Send(written(name)), star(Sorting::Star)];

    // The window open: nothing is allowed at first.
    let count = || (list(Place::Folder(Role::Drafts)).len(), list(Place::Starred).len());
    let before = count();
    for ask in asks("Interdit") {
        assert!(asks::ask(&home, &account, ask).unwrap_err().contains("ne permet pas"));
    }
    assert_eq!(count(), before);
    for right in [Right::Draft, Right::Sort, Right::Send] {
        allow(right, true);
    }
    for ask in asks("Permis fenêtre ouverte") {
        asks::ask(&home, &account, ask).unwrap();
    }
    assert_eq!(count(), (before.0 + 1, before.1 + 1));

    // Whoever it writes to is in sight, and it says nothing of a mail that it
    // may not read.
    let padded = Written { to: format!("Léa <lea@a.example>,{}x@b.example", " ".repeat(300)), ..written("Caché") };
    let answer = || Written { answers: Some(named()), ..written("Réponse") };
    asks::ask(&home, &account, Ask::Draft(padded)).unwrap();
    let hidden = list(Place::Folder(Role::Drafts)).into_iter().find(|draft| draft.subject == "Caché").unwrap();
    assert_eq!(hidden.to, "lea@a.example, x@b.example");
    allow(Right::Read, false);
    assert!(asks::ask(&home, &account, Ask::Draft(answer())).unwrap_err().contains("ne permet pas"));
    allow(Right::Read, true);
    asks::ask(&home, &account, Ask::Draft(answer())).unwrap();
    for draft in
        list(Place::Folder(Role::Drafts)).iter().filter(|draft| ["Caché", "Réponse"].contains(&&*draft.subject))
    {
        store.change(&draft.id.local, Change::Move(Role::Trash)).unwrap();
    }

    let homes = Homes { data: home.data.clone(), tools: home.tools.clone() };
    homes.write_agents().unwrap();
    let call = |name: &str, arguments: Value| {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let mut output = Vec::new();
        mail_store::agents::serve(|| Ok(homes.clone()), format!("{call}\n").as_bytes(), &mut output).unwrap();
        let answer: Value = serde_json::from_slice(&output).unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        serde_json::from_str::<Value>(text).unwrap_or_else(|_| text.into())
    };

    // What does not exist is told in a sentence.
    for (name, arguments, told) in [
        ("envelope_list", json!({"mailbox": "Rien"}), "Le dossier « Rien » n'existe pas. Les dossiers : "),
        ("envelope_list", json!({"page": 0}), "la première est la page 1"),
        ("message_read", json!({"mailbox": mailbox, "message-id": "999999"}), "Aucun mail « 999999 » dans le dossier"),
        ("attachment_list", json!({"mailbox": mailbox, "message-id": "999999"}), "Aucun mail « 999999 »"),
        ("mail_search", json!({"query": "date:zz"}), "« zz » n'est pas une date"),
        ("mail_search", json!({"query": " "}), "Il manque ce qu'il faut chercher"),
        ("mail_search", json!({"query": "a", "account": "x@y.example"}), "Aucun compte n'a cette adresse"),
        ("mail_sort", json!({"mailbox": "Rien", "message-id": seq, "action": "read"}), "Le dossier « Rien » n'existe"),
        ("mail_sort", json!({"mailbox": mailbox, "message-id": "0", "action": "read"}), "Aucun mail « 0 »"),
    ] {
        let answer = call(name, arguments);
        assert!(answer.as_str().is_some_and(|text| text.contains(told)), "{name} : {answer}");
    }
    let run = |words: &[&str]| {
        let mut output = Vec::new();
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        let done = commands::run(&homes, &words, &mut output).unwrap();
        (done, String::from_utf8(output).unwrap())
    };
    let (done, told) = run(&["telecharger", "--dossier", mailbox, "--id", seq, "--piece", "99"]);
    assert!(!done && told.starts_with("Ce mail n'a pas de pièce"), "{told}");

    // It deletes the draft it wrote, not the one the person did.
    let kept = store.save_draft(None, Draft { subject: "À moi".into(), ..Draft::default() }).unwrap();
    let drafts = call("draft_list", json!({}))["accounts"][0]["drafts"].clone();
    assert_eq!((drafts.as_array().unwrap().len(), &drafts[0]["subject"]), (1, &json!("Permis fenêtre ouverte")));
    let delete = |id: &str| asks::ask(&home, &account, Ask::Discard { draft: id.into() });
    assert!(delete(&kept).unwrap_err().contains("Aucun brouillon d'agent"));
    delete(drafts[0]["id"].as_str().unwrap()).unwrap();
    assert_eq!(list(Place::Folder(Role::Drafts)).iter().map(|draft| &*draft.subject).collect::<Vec<_>>(), ["À moi"]);

    // What it sorts is seen at once where it goes, before the server knows,
    // and without waiting for a reception: the window does it.
    asks::ask(&home, &account, star(Sorting::Archive)).unwrap();
    let place = |pending: bool| {
        let has = |list: &Value| list.as_array().unwrap().iter().find(|one| one["id"] == seq).cloned();
        let found = call("mail_search", json!({"query": format!("\"{}\"", mail.subject)}));
        let hit = has(&found["accounts"][0]["hits"]).expect("found");
        let archive = hit["mailboxes"][0].as_str().unwrap().to_owned();
        assert!(archive.ends_with("/Archive") && hit["flags"].to_string().contains("Flagged"), "{hit}");
        assert_eq!(has(&call("envelope_list", json!({}))["envelopes"]), None);
        let listed = has(&call("envelope_list", json!({"mailbox": "Archive"}))["envelopes"]).expect("listed");
        assert_eq!([&hit, &listed].map(|one| one["pending"] == true), [pending; 2], "{hit} {listed}");
        let read = call("message_read", json!({"mailbox": archive, "message-id": seq}));
        assert_eq!(read["subject"], *mail.subject);
        archive
    };
    fs::remove_file(home.data.join("recu.txt")).unwrap();
    let start = Instant::now();
    let archive = place(true);
    println!("Trouvé, listé et lu en {:.1} s", start.elapsed().as_secs_f32());
    assert!(!home.data.join("reception.txt").exists());
    assert_eq!(store.exchange(true).unwrap().sent, 1);

    place(false);
    let back = Ask::Sort { mail: Named { mailbox: archive, message_id: seq.into() }, action: Sorting::Inbox };
    assert!(asks::ask(&home, &account, back).unwrap().contains("INBOX"));
    store.exchange(true).unwrap();

    // An agent that expects a mail has the window receive it at once.
    let goes_on = AtomicBool::new(true);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while goes_on.load(Ordering::Relaxed) {
                if store.is_wanted() {
                    store.exchange(true).expect("exchanged");
                }
                sleep(Duration::from_millis(100));
            }
        });
        let began = SystemTime::now();
        let received = call("mail_receive", json!({}));
        goes_on.store(false, Ordering::Relaxed);
        assert!(received.as_str().unwrap().contains("mails relevés à"), "{received}");
        assert!(fs::metadata(home.data.join("recu.txt")).unwrap().modified().unwrap() >= began);
    });
    // The files of a mail go to one place, whatever is asked.
    let found = call("mail_search", json!({"query": "has:attachment"}));
    if let Some(hit) = found["accounts"][0]["hits"].as_array().unwrap().first() {
        let (folder, id) = (hit["mailboxes"][0].as_str().unwrap(), hit["id"].as_str().unwrap());
        let of = ["--dossier", folder, "--id", id];
        let (_, listed) = run(&[&["pieces"], &of[..]].concat());
        let listed: Value = serde_json::from_str(listed.split("\n\n").next().unwrap()).unwrap();
        let part = ["--piece", listed["attachments"][0]["id"].as_str().unwrap()];
        let elsewhere = home.data.to_string_lossy().into_owned();
        assert!(!run(&[&["telecharger"], &of[..], &part, &["--vers", &elsewhere]].concat()).0);
        let (done, told) = run(&[&["telecharger"], &of[..], &part].concat());
        let told: Value = serde_json::from_str(&told).unwrap();
        let file = PathBuf::from(told["attachments"][0]["path"].as_str().unwrap());
        assert!(done && file.parent().unwrap().ends_with("Downloads/Mail"), "{told}");
        #[cfg(windows)]
        assert!(
            fs::read_to_string(format!("{}:Zone.Identifier", file.display())).unwrap().contains("ZoneId=3"),
            "Windows sait que ce fichier vient d'internet"
        );
        fs::remove_file(file).unwrap();
        println!("Pièce jointe reçue par l'agent");
    }

    // One that opens while another still works loses nothing of either.
    let late = Store::open(home.clone(), account.clone()).unwrap();
    let save = |store: &Store, subject: &str| {
        store.save_draft(None, Draft { subject: subject.into(), ..Draft::default() }).unwrap();
    };
    save(&store, "Du premier");
    save(&late, "Du second");
    let subjects: Vec<_> = late.list(&everywhere(Place::Folder(Role::Drafts))).unwrap();
    for subject in ["À moi", "Du premier", "Du second"] {
        assert!(subjects.iter().any(|draft| draft.subject == subject), "{subject}");
    }
    drop(late);

    // The person sees a mail before it leaves, if they want to: one is sent as
    // they saw it, the other never leaves.
    let ask_first = |sending| Rights::open(&home.data).set_sending(&address, sending).unwrap();
    let states = || {
        let told = call("send_list", json!({}))["accounts"][0]["sends"].clone();
        let states = told.as_array().unwrap().iter().map(|one| one["state"].as_str().unwrap().to_owned());
        states.collect::<Vec<_>>()
    };
    ask_first(Sending::Asked);
    for subject in ["Validé", "Refusé"] {
        let told = asks::ask(&home, &account, Ask::Send(written(subject))).unwrap();
        assert!(told.contains("Rien n'est parti"), "{told}");
    }
    let wrong = Written { to: "léa".into(), ..written("Sans adresse") };
    assert!(asks::ask(&home, &account, Ask::Send(wrong)).is_err());
    assert_eq!(store.exchange(true).unwrap().sent, 0);
    assert_eq!(states(), ["attente"; 2]);
    let [accepted, refused] = &store.requests()[..] else { panic!("deux mails attendent") };
    assert_eq!((&accepted.draft.to, &*accepted.draft.body), (&address, "Voici"));
    let file = home.data.join("envois-agents.json");
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("Voici", "Autre chose")).unwrap();
    store.answer(accepted, true).unwrap();
    store.answer(refused, false).unwrap();
    assert!(store.answer(accepted, true).is_err() && store.answer(refused, true).is_err(), "une seule réponse");
    assert_eq!((store.requests().len(), states()), (0, vec!["accepte".into(), "refuse".into()]));
    assert_eq!(store.exchange(true).unwrap().sent, 1);
    assert_eq!(states(), ["envoye", "refuse"]);

    // Sent by an agent, one that has not left yet stays if the person changes
    // their mind.
    ask_first(Sending::Direct);
    asks::ask(&home, &account, Ask::Send(written("Trop vite"))).unwrap();
    allow(Right::Send, false);
    assert_eq!(store.exchange(true).unwrap().sent, 0);
    assert!(list(Place::Folder(Role::Drafts)).iter().any(|draft| draft.subject == "Trop vite"));
    allow(Right::Send, true);
    ask_first(Sending::Asked);

    // The window closed.
    drop(store);
    // It waits for the next window.
    let told = asks::ask(&home, &account, Ask::Send(written("Fenêtre fermée"))).unwrap();
    assert!(told.contains("Rien n'est parti"), "{told}");
    assert_eq!(states(), ["envoye", "refuse", "attente"]);
    ask_first(Sending::Direct);
    // It then receives by itself, once the last reception is old, and answers
    // meanwhile. Not while something waits: the move above was taken by the
    // server.
    fs::remove_file(home.data.join("recu.txt")).unwrap();
    let base = rusqlite::Connection::open(home.data.join("mails").join("pimdir.db")).unwrap();
    base.execute("UPDATE sources SET covered_at = '2020-01-01T00:00:00.000Z' WHERE covered_at IS NOT NULL", [])
        .unwrap();
    drop(base);
    // What another program would have put there is not followed.
    fs::write(home.data.join("neverest.toml"), "rien de bon").unwrap();
    call("mail_search", json!({"query": "bonjour"}));
    assert!(home.data.join("reception.txt").exists(), "l'agent reçoit quand la fenêtre ne le fait pas");
    assert!(call("mail_receive", json!({})).as_str().unwrap().contains("mails relevés à"));
    assert!(home.data.join("recu.txt").exists());
    asks::ask(&home, &account, star(Sorting::Unstar)).unwrap();
    assert_eq!(asks::ask(&home, &account, Ask::Send(written("Permis fenêtre fermée"))).unwrap(), "Le mail est envoyé.");
    allow(Right::Send, false);
    assert!(asks::ask(&home, &account, Ask::Send(written("Interdit"))).unwrap_err().contains("ne permet pas"));
    let trial = Trial { store: Store::open(home.clone(), account).unwrap(), home };
    trial.wait_for(Role::Inbox, "Permis fenêtre ouverte");
    trial.wait_for(Role::Inbox, "Permis fenêtre fermée");
    let got = trial.wait_for(Role::Inbox, "Validé");
    assert_eq!(trial.store.read(&got.id.local).unwrap().body.trim(), "Voici");
    for never in ["Interdit", "Refusé", "Fenêtre fermée"] {
        assert!(trial.find(Role::Sent, never).is_none() && trial.find(Role::Inbox, never).is_none(), "{never}");
    }
    assert_eq!(trial.store.requests().iter().map(|one| &*one.draft.subject).collect::<Vec<_>>(), ["Fenêtre fermée"]);
    assert_eq!(trial.list(Place::Starred, "").len(), before.1);
}

fn everywhere(place: Place) -> Query {
    Query { place, search: None, unread_only: false, keep: None, blocked: Arc::default() }
}

/// Older mails come by steps, change like the others, and leave this computer
/// alone when the period is made shorter.
#[test]
#[ignore = "il faut le faux Gmail ou le faux Outlook"]
fn the_period_goes_back_and_comes_forward() {
    assert!(var("MAIL_GOOGLE").is_ok() || var("MAIL_MICROSOFT").is_ok(), "jamais sur un vrai compte");
    let subject = "Bien trop ancien";
    let choose = |trial: &Trial, name: &str| {
        let period = Period::ALL.into_iter().find(|period| period.name() == name).unwrap();
        period.keep(&trial.home.data).unwrap();
        for _ in 0..20 {
            let exchange = trial.store.exchange(true).expect("exchanged");
            assert_eq!((exchange.held, exchange.since.is_some()), (0, exchange.goes_on));
            if !exchange.goes_on {
                return;
            }
        }
        panic!("les vieux mails n'en finissent pas");
    };
    let here = open("periode");
    choose(&here, "3 mois");
    assert!(here.find(Role::Inbox, subject).is_none(), "plus de trois mois");
    let recent = here.list(Place::Everywhere, "").len();
    choose(&here, "1 an");
    let old = here.find(Role::Inbox, subject).expect("reçu");
    assert!(here.store.read(&old.id.local).unwrap().body.contains("Plus de 90 jours"));

    // Changed here, and so on the server, in one ordinary exchange.
    here.store.change(&old.id.local, Change::Starred(true)).unwrap();
    let before = here.store.change(&old.id.local, Change::Move(Role::Trash)).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().held, 0);
    here.store.undo(before).unwrap();
    assert_eq!(here.store.exchange(true).unwrap().held, 0);
    let old = here.find(Role::Inbox, subject).expect("revenu");
    assert!(old.starred);

    // It leaves this computer alone, with its body, and is still there.
    choose(&here, "1 mois");
    assert!(here.list(Place::Everywhere, "").iter().all(|mail| mail.subject != subject));
    assert!(here.store.read(&old.id.local).is_err());
    assert!(here.list(Place::Everywhere, "").len() <= recent);
    choose(&here, "Toujours");
    let back = here.find(Role::Inbox, subject).expect("la boîte mail l'a gardé");
    assert!(back.starred && here.store.read(&back.id.local).is_ok());
    let copies = here.list(Place::Everywhere, "").iter().filter(|mail| mail.subject == subject).count();
    assert_eq!(copies, 1);
    here.store.change(&back.id.local, Change::Starred(false)).unwrap();
    here.store.exchange(true).unwrap();
}

/// A whole folder is put away and found again as it was, told to the server or
/// not, and a mail that is no longer there does not hold the others.
#[test]
#[ignore = "il faut le faux Gmail ou le faux Outlook"]
fn many_mails_change_at_once() {
    var("MAIL_GOOGLE").or(var("MAIL_MICROSOFT")).expect("jamais sur un vrai compte");
    let here = open("lot");
    here.store.exchange(true).expect("received");
    let inbox = |trial: &Trial| trial.store.list(&everywhere(Place::Folder(Role::Inbox))).unwrap();
    let mut ids: Vec<String> = inbox(&here).iter().map(|mail| mail.id.local.clone()).collect();
    assert!(ids.len() > 1);
    // One of each kind at least, to come back as it was.
    here.store.change(&ids[0], Change::Seen(true)).unwrap();
    here.store.change(&ids[1], Change::Seen(false)).unwrap();
    here.store.exchange(true).unwrap();
    let before = inbox(&here);
    let done = |ids: &[String], change| -> Vec<_> {
        here.store.change_all(ids, change).into_iter().map(Result::unwrap).collect()
    };
    for change in [Change::Seen(true), Change::Starred(true), Change::Move(Role::Archive), Change::Move(Role::Trash)] {
        let changed = done(&ids, change);
        let now = inbox(&here);
        match change {
            Change::Seen(_) => assert!(now.iter().all(|mail| mail.seen)),
            Change::Starred(_) => assert!(now.iter().all(|mail| mail.starred)),
            Change::Move(_) => assert!(now.is_empty()),
        }
        here.store.undo_all(changed).unwrap();
        assert_eq!(inbox(&here), before, "{change:?}");
    }
    let subjects = |trial: &Trial| {
        let mut all: Vec<_> = inbox(trial).iter().map(|mail| (mail.subject.clone(), mail.seen)).collect();
        all.sort();
        all
    };
    let expected = subjects(&here);
    let deleted = done(&ids, Change::Move(Role::Trash));
    for _ in 0..2 {
        here.store.exchange(true).unwrap();
    }
    let there = open("lot-ailleurs");
    there.store.exchange(true).unwrap();
    assert!(inbox(&here).is_empty() && inbox(&there).is_empty());
    here.store.undo_all(deleted).unwrap();
    for _ in 0..3 {
        here.store.exchange(true).unwrap();
        there.store.exchange(true).unwrap();
    }
    assert_eq!((subjects(&here), subjects(&there)), (expected.clone(), expected));

    ids = inbox(&here).iter().map(|mail| mail.id.local.clone()).collect();
    ids.insert(1, "0:absent".into());
    let outcomes = here.store.change_all(&ids, Change::Move(Role::Archive));
    let refused: Vec<_> = (0..ids.len()).filter(|at| outcomes[*at].is_err()).collect();
    assert_eq!(refused, [1]);
    assert!(inbox(&here).is_empty());
}

/// Taken back while the server is told of the change, mails show again at
/// once: nobody waits for the server.
#[test]
#[ignore = "il faut le faux Gmail ou le faux Outlook"]
fn mails_taken_back_show_at_once() {
    var("MAIL_GOOGLE").or(var("MAIL_MICROSOFT")).expect("jamais sur un vrai compte");
    let here = open("retour");
    here.store.exchange(true).expect("received");
    let inbox = |trial: &Trial| trial.store.list(&everywhere(Place::Folder(Role::Inbox))).unwrap();
    let before = inbox(&here);
    let ids: Vec<String> = before.iter().map(|mail| mail.id.local.clone()).collect();
    assert!(ids.len() > 1);
    // From before Gmail is asked to after it moved them.
    for after in [0, 150, 500, 1000, 1700, 2300] {
        for role in [Role::Archive, Role::Trash] {
            let change = |role| -> Vec<_> {
                here.store.change_all(&ids, Change::Move(role)).into_iter().map(Result::unwrap).collect()
            };
            let changed = change(role);
            assert!(inbox(&here).is_empty());
            scope(|scope| {
                let exchange = scope.spawn(|| here.store.exchange(true));
                sleep(Duration::from_millis(after));
                let start = Instant::now();
                here.store.undo_all(changed).unwrap();
                let took = start.elapsed();
                assert!(took < Duration::from_millis(500), "{role:?} {after} ms : {took:?}");
                // They stay there while the exchange goes on.
                while !exchange.is_finished() {
                    assert_eq!(inbox(&here), before, "{role:?} {after} ms, puis {:?}", start.elapsed());
                    sleep(Duration::from_millis(20));
                }
                assert_eq!(exchange.join().unwrap().unwrap().held, 0);
            });
            assert_eq!(inbox(&here), before);
            // Their text is there, wherever the server has them.
            here.store.read(&ids[0]).unwrap();
            for _ in 0..2 {
                assert_eq!(here.store.exchange(true).unwrap().held, 0);
                assert_eq!(inbox(&here), before);
            }
        }
    }
    // The server has them there too, once it was told of the way back.
    for _ in 0..2 {
        here.store.exchange(true).unwrap();
    }
    let there = open("retour-ailleurs");
    there.store.exchange(true).unwrap();
    assert_eq!(inbox(&there).len(), before.len());
}
