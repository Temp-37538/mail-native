//! The whole way over a mailbox: a fake one of this computer, or a real one
//! kept for tests. It writes to that address alone, and moves only the mails
//! it sent. Nothing printed names the address: the logs are public.
//!
//! Asked for by name, with these variables: `MAIL_OUTILS` (the folder of the
//! programs), `MAIL_ESSAI_ADRESSE`, `MAIL_ESSAI_CLE`, and `MAIL_SERVEURS` for
//! servers other than those the address is known for.
use mail_data::{Change, Draft, Error, Mailbox, Place, Query, Role, Summary};
use mail_store::{Account, Home, Store, Tools};
use std::{
    env::{consts::EXE_SUFFIX, temp_dir, var},
    fs,
    path::PathBuf,
    process::Command,
    sync::Arc,
    thread::sleep,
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
    let vault = match cfg!(windows) {
        true => vec![program("coffre").to_string_lossy().into_owned(), "lire".into()],
        false => vec!["sh".into(), "-c".into(), "printf %s \"$MAIL_CLE\"".into()],
    };
    let tools = Tools { neverest: program("neverest"), himalaya: program("himalaya"), vault };
    Home { data: temp_dir().join(format!("mail-store-{name}-{}", std::process::id())), tools }
}

fn open(name: &str) -> Trial {
    let home = home(name);
    let account = Account::connect(&home, &var("MAIL_ESSAI_ADRESSE").unwrap(), &var("MAIL_ESSAI_CLE").unwrap());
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
    let is_fake = var("MAIL_SERVEURS").is_ok();
    let address = var("MAIL_ESSAI_ADRESSE").unwrap();
    if is_fake {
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
    assert!(!mail.seen && mail.from.address == address);
    assert!(mail.preview.starts_with("Bonjour, Voilà un « essai »"), "aperçu : {}", mail.preview);
    assert_eq!(here.store.read(&mail.id).unwrap().body, body);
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
