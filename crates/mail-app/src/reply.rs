//! What a new mail starts from when it answers or forwards another.
use crate::clock;
use mail_data::{
    Draft, Message, Role,
    text::{address_of, is_address, people},
};
use std::collections::HashSet;

/// A hundred pages: laying out more would hold the window.
const LONGEST: usize = 200_000;

/// The text of a mail, as much of it as can be shown.
pub fn shortened(body: &str) -> String {
    match body.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}\n\n[Mail trop long : la suite n'est pas affichée.]", &body[..end]),
        None => body.to_owned(),
    }
}

/// `Re: …`, once.
fn prefixed(prefix: &str, subject: &str) -> String {
    let known = subject.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    if known { subject.to_owned() } else { format!("{prefix} {subject}") }
}

/// Whether the mail was sent from the mailbox it is in, whose address is `own`.
/// One from another address of the person is a mail received like any other:
/// they may write from one to the other, or have both in a same mail.
pub fn is_sent(folder: Role, from: &str, own: &str) -> bool {
    folder == Role::Sent || from.eq_ignore_ascii_case(own)
}

/// The valid ones, each once, without those `known`.
fn others(addresses: &[String], known: &mut HashSet<String>) -> Vec<String> {
    let wanted = |address: &&String| is_address(address) && known.insert(address.to_lowercase());
    addresses.iter().filter(wanted).cloned().collect()
}

/// The answer to a mail sent goes on with those it went to. `own` is the
/// address of the mailbox the mail is in.
pub fn reply(message: &Message, own: &str) -> Draft {
    let quoted: String = shortened(&message.body).lines().map(|line| format!("> {line}\n")).collect();
    let mut went_to = Vec::new();
    if is_sent(message.folder, &message.from.address, own) {
        went_to = others(&message.went_to, &mut HashSet::from([own.to_lowercase()]));
        if went_to.is_empty() {
            // To oneself alone.
            went_to = others(&message.went_to, &mut HashSet::new());
        }
    }
    // Where the sender asks for it: the person is told, see `Draft::instead_of`.
    let elsewhere = went_to.is_empty() && !message.reply_to.is_empty();
    let to = if elsewhere { message.reply_to.clone() } else { went_to };
    Draft {
        to: if to.is_empty() { message.from.address.clone() } else { to.join(", ") },
        instead_of: elsewhere.then(|| message.from.address.clone()),
        subject: prefixed("Re:", &message.subject),
        body: format!("\n\nLe {}, {} a écrit :\n{quoted}", clock::long(message.date), message.from.name),
        ..Draft::default()
    }
}

/// The same, to everyone the mail went to but this mailbox.
pub fn reply_all(message: &Message, own: &str) -> Draft {
    let draft = reply(message, own);
    let mut known: HashSet<String> = people(&draft.to).filter_map(address_of).collect();
    // Who asks for the answers elsewhere does not get them twice.
    known.extend([message.from.address.to_lowercase(), own.to_lowercase()]);
    let [to, cc] = [&message.went_to, &message.copied_to].map(|all| others(all, &mut known));
    let to = [vec![draft.to.clone()], to].concat().join(", ");
    Draft { to, cc: cc.join(", "), ..draft }
}

pub fn has_others(message: &Message, own: &str) -> bool {
    let (one, all) = (reply(message, own), reply_all(message, own));
    (one.to, one.cc) != (all.to, all.cc)
}

/// Where the typing of a mail taken up again goes on: before what it quotes.
pub fn typed(body: &str) -> usize {
    let quote = body.find(" a écrit :\n> ").and_then(|at| body[..at].rfind("\n\nLe "));
    let quote = quote.or_else(|| body.find("\n\n---------- Mail transféré"));
    quote.unwrap_or(body.len())
}

pub fn forward(message: &Message) -> Draft {
    let Message { from, subject, date, .. } = message;
    let body = shortened(&message.body);
    Draft {
        to: String::new(),
        subject: prefixed("Tr:", subject),
        body: format!(
            "\n\n---------- Mail transféré ----------\nDe : {} <{}>\nDate : {}\nObjet : {subject}\n\n{body}",
            from.name,
            from.address,
            clock::long(*date),
        ),
        ..Draft::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "moi@boite.example";

    fn reply(message: &Message) -> Draft {
        super::reply(message, OWN)
    }
    use mail_data::{MailId, Person};

    fn message(subject: &str) -> Message {
        Message {
            id: MailId { account: 1, local: "1".into() },
            folder: Role::Inbox,
            from: Person { name: "Léa".into(), address: "lea@atelier.example".into() },
            to: "moi@boite.example".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: subject.into(),
            date: 0,
            body: "Bonjour,\n\nÀ demain.".into(),
            page: None,
            attachments: Vec::new(),
            files: Vec::new(),
            reply_to: Vec::new(),
            went_to: vec!["moi@boite.example".into()],
            copied_to: Vec::new(),
            answers: None,
            instead_of: None,
            bold: Default::default(),
        }
    }

    #[test]
    fn a_mail_taken_up_again_goes_on_before_its_quote() {
        for start in [reply(&message("Plans")).body, forward(&message("Plans")).body] {
            assert_eq!(typed(&format!("Merci{start}")), 5);
        }
        assert_eq!(typed("Merci"), 5);
    }

    #[test]
    fn a_reply_goes_to_the_sender_and_quotes_the_mail() {
        let draft = reply(&message("Plans"));
        assert_eq!((draft.to.as_str(), draft.subject.as_str()), ("lea@atelier.example", "Re: Plans"));
        assert!(draft.body.starts_with("\n\nLe "));
        assert!(draft.body.ends_with("> Bonjour,\n> \n> À demain.\n"));
    }

    #[test]
    fn a_reply_goes_where_the_sender_asks_and_it_is_told() {
        let asked = ["aide@atelier.example", "lea@atelier.example"].map(String::from);
        let draft = reply(&Message { reply_to: asked[..1].to_vec(), ..message("Plans") });
        assert_eq!((&*draft.to, draft.instead_of.as_deref()), (&*asked[0], Some("lea@atelier.example")));
        let draft = reply(&Message { reply_to: asked.to_vec(), ..message("Plans") });
        assert_eq!(draft.to, "aide@atelier.example, lea@atelier.example");
        assert_eq!(reply(&message("Plans")).instead_of, None);
        assert_eq!(forward(&Message { reply_to: asked.to_vec(), ..message("Plans") }).instead_of, None);
    }

    #[test]
    fn a_reply_to_ones_own_mail_goes_to_those_it_went_to() {
        let from = Person { name: "Moi".into(), address: "moi@boite.example".into() };
        let sent = |to: &[&str]| Message {
            from: from.clone(),
            went_to: to.iter().map(|one| one.to_string()).collect(),
            reply_to: vec!["ailleurs@boite.example".into()],
            ..message("Plans")
        };
        let draft = reply(&sent(&["lea@atelier.example", "zoe@c.example", "groupe"]));
        assert_eq!((&*draft.to, draft.instead_of), ("lea@atelier.example, zoe@c.example", None));
        // To hidden people alone, or to oneself.
        assert_eq!(reply(&sent(&[])).to, "ailleurs@boite.example");
        assert_eq!(reply(&sent(&["moi@boite.example"])).to, "moi@boite.example");
    }

    /// The person has the three addresses, and is in the mailbox of `OWN`.
    #[test]
    fn a_mail_between_ones_own_addresses_is_answered_like_any_other() {
        let mail = |folder, from: &str, to: &[&str]| Message {
            folder,
            from: Person { name: "Moi".into(), address: from.into() },
            went_to: to.iter().map(|one| one.to_string()).collect(),
            ..message("Plans")
        };
        let (second, third) = ("perso@courrier.example", "contact@mon-atelier.example");
        let received = mail(Role::Inbox, second, &["Moi@boite.example", third]);
        assert_eq!(reply(&received).to, second);
        assert_eq!(reply_all(&received, OWN).to, format!("{second}, {third}"));
        assert!(has_others(&received, OWN));
        assert!(!has_others(&mail(Role::Inbox, second, &[OWN]), OWN));
        // Sent from here, to oneself too, or under another name of the mailbox.
        assert_eq!(reply(&mail(Role::Archive, OWN, &[OWN, third])).to, third);
        assert_eq!(reply(&mail(Role::Sent, "alias@boite.example", &[third])).to, third);
    }

    #[test]
    fn everyone_is_answered_once_and_never_oneself() {
        let all = |went: &[&str], copied: &[&str], reply_to: &[&str]| {
            let addresses = |all: &[&str]| all.iter().map(|one| one.to_string()).collect::<Vec<_>>();
            let message = Message {
                went_to: addresses(went),
                copied_to: addresses(copied),
                reply_to: addresses(reply_to),
                ..message("Plans")
            };
            let draft = reply_all(&message, OWN);
            (draft.to, draft.cc, has_others(&message, OWN))
        };
        let lea = message("").from.address;
        assert_eq!(all(&["Moi@boite.example"], &[], &[]), (lea.clone(), String::new(), false));
        let told = all(&["moi@boite.example", "zoe@c.example"], &["ZOE@c.example", "max@c.example", "groupe"], &[]);
        assert_eq!(told, (format!("{lea}, zoe@c.example"), "max@c.example".into(), true));
        // They want the answers elsewhere.
        let told = all(&["moi@boite.example"], &[&lea, "max@c.example"], &["aide@c.example"]);
        assert_eq!(told, ("aide@c.example".into(), "max@c.example".into(), true));
        // A list that is copied to itself.
        assert_eq!(
            all(&["liste@c.example"], &[], &["liste@c.example"]),
            ("liste@c.example".into(), String::new(), false)
        );
    }

    #[test]
    fn a_text_without_end_is_cut() {
        assert_eq!(shortened("é à"), "é à");
        let cut = shortened(&"é".repeat(LONGEST + 1));
        assert!(cut.starts_with(&"é".repeat(LONGEST)) && cut.ends_with("n'est pas affichée.]"));
    }

    #[test]
    fn a_prefix_is_not_repeated() {
        assert_eq!(reply(&message("RE: Plans")).subject, "RE: Plans");
        assert_eq!(forward(&message("Re: Plans")).subject, "Tr: Re: Plans");
        // Shorter than the prefix, or cut inside a letter.
        assert_eq!(reply(&message("é")).subject, "Re: é");
        assert_eq!(reply(&message("ééé")).subject, "Re: ééé");
    }

    #[test]
    fn a_forward_has_no_one_to_go_to_yet() {
        let draft = forward(&message("Plans"));
        assert!(draft.to.is_empty());
        assert!(draft.body.contains("De : Léa <lea@atelier.example>") && draft.body.ends_with("À demain."));
    }
}
