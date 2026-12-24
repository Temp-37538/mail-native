//! The whole way over a mailbox: a fake one of this computer, or a real one
//! kept for tests. It writes to that address alone, and moves only the mails
//! it sent. Nothing printed names the address: the logs are public.
//!
//! Asked for by name, with these variables: `MAIL_OUTILS` (the folder of the
//! programs), `MAIL_ESSAI_ADRESSE`, `MAIL_ESSAI_CLE`, and `MAIL_SERVEURS` for
//! servers other than those the address is known for. `MAIL_GOOGLE`, the folder
//! of `outils/faux-google`, stands for the last two, and so does
//! `MAIL_MICROSOFT`, the one of `outils/faux-microsoft`.
use mail_data::{Change, Draft, Error, Mailbox, Place, Query, Role, Summary};
use mail_store::{Account, Home, Store, Tools};
use std::{
    env::{consts::EXE_SUFFIX, temp_dir, var},
    fs,
    path::PathBuf,
    process::Command,
    sync::Arc,
    sync::atomic::AtomicBool,
    thread::{sleep, spawn},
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
        google: tools.join("google.toml"),
        microsoft: tools.join("microsoft.toml"),
        vault,
    };
    Home { data: temp_dir().join(format!("mail-store-{name}-{}", std::process::id())), tools }
}

/// The fake services accept at once: a browser would only follow it.
fn accept(page: &str) {
    let page = page.to_owned();
    spawn(move || {
        // Ortie may not listen yet.
        let follow = ["-s", "-L", "--retry", "20", "--retry-connrefused", "--retry-delay", "1", &page];
        Command::new("curl").args(follow).output().unwrap();
    });
}

fn open(name: &str) -> Trial {
    let home = home(name);
    let given_up = AtomicBool::new(false);
    let account = if var("MAIL_GOOGLE").is_ok() {
        Account::connect_google(&home, accept, &given_up)
    } else if var("MAIL_MICROSOFT").is_ok() {
        Account::connect_outlook(&home, &var("MAIL_ESSAI_ADRESSE").unwrap(), accept, &given_up)
    } else {
        Account::connect(&home, &var("MAIL_ESSAI_ADRESSE").unwrap(), &var("MAIL_ESSAI_CLE").unwrap())
    };
    let account = account.expect("connected");
    assert_eq!(Account::saved(&home).as_ref(), Some(&account));
    Trial { store: Store::open(home.clone(), account).expect("opened"), home }
}

impl Trial {
    fn list(&self, place: Place, text: &str) -> Vec<Arc<Summary>> {
        self.store.list(&Query { place, text: text.into(), unread_only: false, keep: None }).expect("listed")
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
            assert!(start.elapsed() < Duration::from_secs(180), "un mail n'arrive pas dans {role:?}");
            sleep(Duration::from_secs(3));
        }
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
    let folders = here.store.folders().unwrap();
    println!("Dossiers : {:?}", folders.iter().map(|folder| folder.role).collect::<Vec<_>>());

    // Written, sent, received, found, read.
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let subject = format!("Essai de la fenêtre {stamp}");
    let word = format!("mot{stamp}");
    let body = format!("Bonjour,\n\nVoilà un « essai » avec {word} dedans.");
    here.send(Draft { to: address.clone(), subject: subject.clone(), body: body.clone(), answers: None });
    let start = Instant::now();
    let mail = here.wait_for(Role::Inbox, &subject);
    println!("Mail reçu {:.0} s après l'envoi", start.elapsed().as_secs_f32());
    println!("Arrivé déjà lu : {}", mail.seen);
    assert!(mail.from.address == address, "un autre expéditeur");
    assert!(mail.preview.starts_with("Bonjour, Voilà un « essai »"), "aperçu : {}", mail.preview);
    // AgentMail signs what it sends.
    assert!(here.store.read(&mail.id).unwrap().body.starts_with(&body));
    let found = |text: &str| here.list(Place::Everywhere, text).iter().filter(|found| found.subject == subject).count();
    assert_eq!((found(&word), found(&word[..8]), found("fenetre essai"), found("zzzz")), (1, 1, 1, 0));

    // Answered.
    let answer = format!("Re: {subject}");
    let draft =
        Draft { to: address, subject: answer.clone(), body: "Bien reçu.".into(), answers: Some(mail.id.clone()) };
    here.send(draft);
    here.wait_for(Role::Inbox, &answer);
    println!("Copie dans les envoyés : {}", here.find(Role::Sent, &subject).is_some());

    // Changed here, and so on the server: another computer sees it.
    here.store.change(&mail.id, Change::Seen(true)).unwrap();
    here.store.change(&mail.id, Change::Starred(true)).unwrap();
    let before = here.store.change(&mail.id, Change::Move(Role::Trash)).unwrap();
    assert!(here.find(Role::Inbox, &subject).is_none() && here.find(Role::Trash, &subject).is_some());
    here.store.undo(before).unwrap();
    let back = here.find(Role::Inbox, &subject).expect("revenu");
    assert_eq!((&back.id, back.seen, back.starred), (&mail.id, true, true));
    here.store.exchange(true).unwrap();
    let there = open("ailleurs");
    let seen = there.wait_for(Role::Inbox, &subject);
    assert!(seen.seen && seen.starred, "lu et suivi sur le serveur");

    // Taken back once the server knows, too.
    let before = here.store.change(&mail.id, Change::Move(Role::Trash)).unwrap();
    here.store.exchange(true).unwrap();
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Inbox, &subject).is_some_and(|mail| mail.seen && mail.starred));

    for subject in [&subject, &answer] {
        let mail = here.find(Role::Inbox, subject).unwrap();
        here.store.change(&mail.id, Change::Move(Role::Trash)).unwrap();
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

#[test]
#[ignore = "il faut le faux Google"]
fn gmail_is_connected_refused_and_left() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let nobody = home("abandon");
    let given_up = Account::connect_google(&nobody, |_| {}, &AtomicBool::new(true));
    assert!(matches!(given_up, Err(Error::Refused(_))));
    let refuse = |page: &str| {
        // What Google answers to « Annuler ».
        let query = |name: &str| page.split(['?', '&']).find_map(|part| part.strip_prefix(name)).unwrap().to_owned();
        let back = query("redirect_uri=").replace("%3A", ":").replace("%2F", "/");
        accept(&format!("{back}?error=access_denied&state={}", query("state=")));
    };
    let refused = Account::connect_google(&nobody, refuse, &AtomicBool::new(false));
    assert!(matches!(&refused, Err(Error::Refused(why)) if why.contains("pas donné l'accès")), "{refused:?}");
    assert_eq!(Account::saved(&nobody), None);
    fs::remove_dir_all(nobody.data).unwrap();

    let here = open("gmail");
    here.store.exchange(true).expect("received");
    let roles: Vec<_> = here.store.folders().unwrap().iter().map(|folder| folder.role).collect();
    for role in [Role::Inbox, Role::Sent, Role::Archive, Role::Spam, Role::Trash] {
        assert!(roles.contains(&role), "{role:?} manque");
    }
    let mail = here.find(Role::Inbox, "Votre relevé de décembre est disponible").expect("reçu");
    let body = here.store.read(&mail.id).unwrap().body;
    assert!(body.contains("Votre relevé du mois de décembre est disponible."), "{body}");
    let before = here.store.change(&mail.id, Change::Move(Role::Archive)).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Archive, &mail.subject).is_some() && here.find(Role::Inbox, &mail.subject).is_none());
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    assert!(here.find(Role::Inbox, &mail.subject).is_some());

    here.store.forget().unwrap();
    assert_eq!(Account::saved(&here.home), None);
    assert_eq!(mail_store::vault::read("compte-1").unwrap(), None);
}

/// Gmail keeps one copy of a mail: what leaves its trash must stay the same.
#[test]
#[ignore = "il faut le faux Google"]
fn gmail_gives_back_what_was_deleted() {
    var("MAIL_GOOGLE").expect("jamais sur un vrai compte");
    let here = open("corbeille");
    here.store.exchange(true).expect("received");
    let sent = "Envoyé puis repris";
    here.send(Draft { to: "ami@bien.example".into(), subject: sent.into(), body: "x".into(), answers: None });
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
        let before = here.store.change(&mail.id, Change::Move(Role::Trash)).unwrap();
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
    here.store.change(&mail.id, Change::Move(Role::Archive)).unwrap();
    here.store.exchange(true).unwrap();
    here.store.undo(trash(Role::Archive, received)).unwrap();
    check(Role::Archive, received);

    // Brought back from the trash itself, and that taken back too.
    trash(Role::Archive, received);
    let mail = here.find(Role::Trash, received).unwrap();
    let before = here.store.change(&mail.id, Change::Move(Role::Inbox)).unwrap();
    assert!(here.find(Role::Inbox, received).is_some(), "se voit aussitôt");
    here.store.undo(before).unwrap();
    here.store.exchange(true).unwrap();
    let mail = here.find(Role::Trash, received).expect("de nouveau supprimé");
    here.store.change(&mail.id, Change::Move(Role::Inbox)).unwrap();
    check(Role::Inbox, received);

    // Without internet: deleted, tried, taken back.
    let config = here.home.data.join("neverest.toml");
    let online = fs::read_to_string(&config).unwrap();
    let offline: Vec<_> = online
        .lines()
        .map(|l| if l.starts_with("gmail.proxy") { "gmail.proxy.url = \"http://127.0.0.1:9\"" } else { l })
        .collect();
    let mail = here.find(Role::Inbox, received).unwrap();
    let before = here.store.change(&mail.id, Change::Move(Role::Trash)).unwrap();
    fs::write(&config, offline.join("\n")).unwrap();
    assert!(here.store.exchange(true).is_err(), "hors ligne");
    here.store.undo(before).unwrap();
    fs::write(&config, online).unwrap();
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
    here.store.change(&mail.id, Change::Move(Role::Archive)).unwrap();
    let draft = |subject: &str| Draft {
        to: "a@b.example".into(),
        subject: subject.into(),
        body: "Bonjour".into(),
        answers: None,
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
