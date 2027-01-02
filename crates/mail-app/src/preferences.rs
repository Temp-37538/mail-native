//! What the person chose in the settings, kept from one start to the next.
use crate::{arrivals::Notice, native};
use mail_data::Page;
use mail_store::{Images, Period, Right, Rights, Sending, Signature, Signatures, commands};
use std::{cell::RefCell, env, fs, path::PathBuf, rc::Rc};
use zgx::reactive::{Runtime, Signal};

/// How long a mail waits before it leaves, in seconds.
pub const DELAYS: [u32; 5] = [0, 5, 10, 20, 30];
const DELAY: u32 = 5;

const IMAGES: &str = "images";
const SEND_DELAY: &str = "delai-envoi";
const BACKGROUND: &str = "arriere-plan";
const NOTICES: &str = "notifications";

/// The file they are in, in the folder of the app.
const FILE: &str = "reglages.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    pub always_images: bool,
    pub send_delay: u32,
    pub background: bool,
    pub notices: bool,
}

impl Saved {
    /// One line each. What is not there, or not understood, is as at first.
    fn read(text: &str) -> Self {
        let value = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(" : "));
        let delay = value(SEND_DELAY).and_then(|value| value.trim().parse().ok());
        Self {
            always_images: value(IMAGES) == Some("oui"),
            send_delay: delay.filter(|delay| DELAYS.contains(delay)).unwrap_or(DELAY),
            background: value(BACKGROUND) == Some("oui"),
            notices: value(NOTICES) != Some("non"),
        }
    }

    fn write(self) -> String {
        let word = |on| if on { "oui" } else { "non" };
        format!(
            "{IMAGES} : {}\n{SEND_DELAY} : {}\n{BACKGROUND} : {}\n{NOTICES} : {}\n",
            word(self.always_images),
            self.send_delay,
            word(self.background),
            word(self.notices)
        )
    }

    /// `data` is the folder of the app.
    pub fn of(data: Option<&PathBuf>) -> Self {
        Self::read(&data.and_then(|data| fs::read_to_string(data.join(FILE)).ok()).unwrap_or_default())
    }
}

pub type Notify = Rc<dyn Fn(Vec<Notice>)>;

pub struct Preferences {
    /// None for the fake mailboxes, which change nothing on this computer.
    pub data: Option<PathBuf>,
    /// Whether the pictures of a mail are fetched without asking.
    pub always_images: Signal<bool>,
    pub send_delay: Signal<u32>,
    /// How far back the mails are received, in a file of its own: the agents
    /// read it too.
    pub period: Signal<Period>,
    /// Whether the app starts with Windows, out of sight, and stays there once
    /// its window is closed.
    pub background: Signal<bool>,
    /// Whether Windows tells of the mails that arrive.
    pub notices: Signal<bool>,
    /// What agents may do.
    pub rights: RefCell<Rights>,
    pub rights_changed: Signal<u32>,
    /// What the mails of each address end with.
    signatures: RefCell<Signatures>,
    /// The mails whose images are fetched without asking again.
    images: RefCell<Images>,
    /// Counts their changes, for the mail being written.
    pub signatures_changed: Signal<u32>,
    /// Whether Claude Code was taught to read the mails.
    pub skill: Signal<bool>,
    /// Has Windows show these, unless the window is in front.
    pub notify: RefCell<Option<Notify>>,
    /// Ends the app, window hidden or not.
    pub quit: RefCell<Option<Rc<dyn Fn()>>>,
}

impl Preferences {
    pub fn new(data: Option<PathBuf>, r: &Runtime) -> Rc<Self> {
        let saved = Saved::of(data.as_ref());
        if data.is_some() {
            // The program may have moved since.
            native::refresh(saved.background);
        }
        let rights = Rights::open(data.as_deref().unwrap_or(&env::temp_dir().join("mail-native-demo")));
        let period = data.as_deref().map(Period::of).unwrap_or_default();
        let skill = data.is_some() && commands::has_skill();
        let signatures = RefCell::new(Signatures::open(data.as_deref()));
        let images = RefCell::new(Images::open(data.as_deref()));
        Rc::new(Self {
            data,
            images,
            signatures,
            signatures_changed: r.signal(0),
            skill: r.signal(skill),
            rights: RefCell::new(rights),
            rights_changed: r.signal(0),
            always_images: r.signal(saved.always_images),
            send_delay: r.signal(saved.send_delay),
            period: r.signal(period),
            background: r.signal(saved.background),
            notices: r.signal(saved.notices),
            notify: RefCell::default(),
            quit: RefCell::default(),
        })
    }

    fn keep(&self) -> Result<(), String> {
        let Some(data) = &self.data else { return Ok(()) };
        let saved = Saved {
            always_images: self.always_images.with_untracked(|on| *on),
            send_delay: self.send_delay.with_untracked(|delay| *delay),
            background: self.background.with_untracked(|on| *on),
            notices: self.notices.with_untracked(|on| *on),
        };
        fs::write(data.join(FILE), saved.write()).map_err(|error| error.to_string())
    }

    pub fn show_images(&self, on: bool) -> Result<(), String> {
        self.always_images.set(on);
        self.keep()
    }

    /// Tells whether a mail of this address shows its images from the internet.
    pub fn shows_images(&self, address: &str) -> impl Fn(&Page) -> bool + Send + 'static {
        let (always, asked) = (self.always_images.with_untracked(|on| *on), self.images.borrow().of(address));
        move |page| always || asked.contains(&page.print)
    }

    /// Keeps that these mails show theirs. They alone: not their senders.
    pub fn show_images_of(&self, address: &str, mails: Vec<String>) -> Result<(), String> {
        self.images.borrow_mut().show(address, mails).map_err(|error| error.to_string())
    }

    /// The address leaves this computer.
    pub fn forget_images_of(&self, address: &str) -> Result<(), String> {
        self.images.borrow_mut().forget(address).map_err(|error| error.to_string())
    }

    pub fn wait_before_sending(&self, seconds: u32) -> Result<(), String> {
        self.send_delay.set(seconds);
        self.keep()
    }

    pub fn receive_since(&self, period: Period) -> Result<(), String> {
        if let Some(data) = &self.data {
            period.keep(data).map_err(|error| error.to_string())?;
        }
        self.period.set(period);
        Ok(())
    }

    pub fn stay_in_background(&self, on: bool) -> Result<(), String> {
        if self.data.is_some() && !native::start_with_windows(on) {
            return Err("Windows a refusé ce réglage.".into());
        }
        self.background.set(on);
        self.keep()
    }

    pub fn tell_of_mails(&self, on: bool) -> Result<(), String> {
        self.notices.set(on);
        self.keep()
    }

    pub fn signature(&self, address: &str) -> Signature {
        self.signatures.borrow().of(address)
    }

    pub fn sign(&self, address: &str, signature: Signature) -> Result<(), String> {
        // Changed here even when the file cannot be written.
        let kept = self.signatures.borrow_mut().set(address, signature);
        self.signatures_changed.update(|count| *count += 1);
        kept.map_err(|error| error.to_string())
    }

    pub fn allow(&self, addresses: &[String], right: Right, on: bool) -> Result<(), String> {
        self.say(addresses, |rights, address| rights.set(address, right, on))
    }

    pub fn let_send(&self, addresses: &[String], sending: Sending) -> Result<(), String> {
        self.say(addresses, |rights, address| rights.set_sending(address, sending))
    }

    fn say(
        &self,
        addresses: &[String],
        set: impl Fn(&mut Rights, &str) -> Result<(), mail_data::Error>,
    ) -> Result<(), String> {
        let mut rights = self.rights.borrow_mut();
        let outcome = addresses.iter().try_for_each(|one| set(&mut rights, one).map_err(|error| error.to_string()));
        drop(rights);
        self.rights_changed.update(|count| *count += 1);
        outcome
    }

    /// Adds a file for Claude Code out of the folder of the app, or removes it.
    pub fn teach_claude_code(&self, on: bool) -> Result<(), String> {
        if self.data.is_some() {
            let done = match on {
                true => commands::install_skill(&env::current_exe().map_err(|error| error.to_string())?),
                false => commands::remove_skill(),
            };
            done.map_err(|error| error.to_string())?;
        }
        self.skill.set(on);
        Ok(())
    }

    /// Has Windows know the app as one that writes mails, then opens the page
    /// where the person chooses it: Windows lets no app do it by itself.
    pub fn become_mail_client(&self) -> Result<(), String> {
        match self.data.is_none() || native::offer_as_mail_client() {
            true => Ok(()),
            false => Err("Windows a refusé d'ajouter l'appli à sa liste.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::Trial;

    #[test]
    fn what_is_chosen_is_found_again_and_the_rest_is_as_at_first() {
        let first = Saved { always_images: false, send_delay: DELAY, background: false, notices: true };
        assert_eq!(Saved::read(""), first);
        assert_eq!(Saved::read("images : peut-être\ndelai-envoi : 7\n"), first);
        let chosen = Saved { always_images: true, send_delay: 30, background: true, notices: false };
        assert_eq!(Saved::read(&chosen.write()), chosen);
    }

    #[test]
    fn images_are_shown_for_the_mail_they_were_asked_for() {
        let here = Trial::new();
        let preferences = &here.app.preferences;
        let page = |print: &str| {
            let (images, lying) = Default::default();
            Page { html: String::new(), images, remote: true, print: print.into(), lying }
        };
        let shows = |address: &str, print: &str| preferences.shows_images(address)(&page(print));
        assert!(!shows("a@x.example", "1"));
        preferences.show_images_of("a@x.example", vec!["1".into()]).unwrap();
        assert!(shows("a@x.example", "1") && !shows("a@x.example", "2") && !shows("b@x.example", "1"));
        preferences.forget_images_of("a@x.example").unwrap();
        assert!(!shows("a@x.example", "1"));
        preferences.show_images(true).unwrap();
        assert!(shows("a@x.example", "2"));
    }
}
