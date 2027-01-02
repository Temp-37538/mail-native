//! The mail open, with those of its conversation: read together, then written
//! as one page when one of them is laid out by its sender.
use crate::{
    clock, files, reply,
    sheet::{Content, Mails, in_our_font},
    ui::{Icon, initial, weight},
};
use mail_data::{Accounts, Error, MailId, Message, Page, Role, Summary, text::short_line};
use std::{rc::Rc, sync::Arc};

/// How many mails of a conversation are read at first: the latest.
pub const MOST: usize = 30;
/// How many of those a mail went to are named.
const NAMED: usize = 300;

/// A mail as a part of the page of its conversation.
struct Leaf {
    html: String,
    /// Its colours could not be changed: it keeps its white.
    is_light: bool,
    /// Whether it asks for its images from the internet.
    remote: bool,
}

/// What is read of the mails to open, away from the window.
pub struct Read {
    messages: Vec<Message>,
    leaves: Vec<Leaf>,
    earlier: usize,
    first: usize,
}

pub struct Opened {
    /// The oldest first. There is always one.
    pub messages: Vec<Rc<Message>>,
    /// The page of each, when one of several has one.
    leaves: Vec<Leaf>,
    /// How many older ones are not read.
    pub earlier: usize,
    /// The one to begin with: the first not read yet, or the latest.
    pub first: usize,
    /// Which of them the person wrote.
    own: Vec<bool>,
    /// Whether the latest went to others than the one who gets a reply.
    pub has_others: bool,
}

/// Whether a mail hands on another one: that is not to be folded.
fn is_forward(subject: &str) -> bool {
    let subject = subject.trim_start().to_lowercase();
    ["tr:", "tr :", "fwd:", "fw:"].iter().any(|start| subject.starts_with(start))
}

fn leaf(at: usize, message: &Message, is_oldest: bool, original: bool, remote: bool) -> Leaf {
    let folds = !is_oldest && !is_forward(&message.subject);
    let laid_out = message.page.as_ref().and_then(|page| {
        let html = in_our_font(&page.html);
        let dark = if original { None } else { mail_store::dark(&html) };
        let html = mail_store::enclosed(dark.as_deref().unwrap_or(&html), at, folds, remote)?;
        Some(Leaf { html, is_light: dark.is_none(), remote })
    });
    laid_out.unwrap_or_else(|| {
        let html = mail_store::enclosed_text(&reply::shortened(&message.body), folds);
        Leaf { html, is_light: false, remote }
    })
}

/// In the place of a mail of a conversation that cannot be read.
fn unread(mail: &Summary, error: &Error) -> Message {
    Message {
        id: mail.id.clone(),
        folder: mail.folder,
        from: mail.from.clone(),
        to: mail.to.clone(),
        cc: String::new(),
        bcc: String::new(),
        subject: mail.subject.clone(),
        date: mail.date,
        body: format!("Ce mail ne s'ouvre pas. {error}"),
        bold: Default::default(),
        page: None,
        attachments: Vec::new(),
        files: Vec::new(),
        reply_to: Vec::new(),
        went_to: Vec::new(),
        copied_to: Vec::new(),
        answers: None,
        instead_of: None,
    }
}

fn does_show(message: &Message, shows: &dyn Fn(&Page) -> bool) -> bool {
    message.page.as_ref().is_some_and(|page| page.remote && shows(page))
}

/// Reads a mail, and the `most` latest of its conversation when `folder` is
/// where conversations are listed. `shows` tells which show their images from
/// the internet.
pub fn read(
    accounts: &Accounts,
    id: &MailId,
    folder: Option<Role>,
    most: usize,
    shows: &dyn Fn(&Page) -> bool,
) -> Result<Read, Error> {
    let mails = folder.map(|folder| accounts.conversation(id, folder)).transpose()?.unwrap_or_default();
    if mails.len() < 2 {
        return Ok(Read { messages: vec![accounts.read(id)?], leaves: Vec::new(), earlier: 0, first: 0 });
    }
    let earlier = mails.len().saturating_sub(most);
    let mails = &mails[earlier..];
    let first = mails.iter().position(|mail| !mail.seen).unwrap_or(mails.len() - 1);
    let messages: Vec<_> =
        mails.iter().map(|mail| accounts.read(&mail.id).unwrap_or_else(|error| unread(mail, &error))).collect();
    let is_laid_out = messages.iter().any(|message| message.page.is_some());
    let leaves = messages.iter().enumerate().filter(|_| is_laid_out);
    let leaves =
        leaves.map(|(at, message)| leaf(at, message, earlier + at == 0, false, does_show(message, shows))).collect();
    Ok(Read { messages, leaves, earlier, first })
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The styles of the page around the mails. No mail can change them.
const STYLES: &str = "\
    body { padding: 0 20px 24px }\
    article { padding: 22px 0 26px; border-top: 1px solid #323232; scroll-margin-top: 0 }\
    article:first-of-type { border-top: 0; padding-top: 6px }\
    header { display: flex; align-items: center; gap: 10px; font-size: 13px; line-height: 20px; color: #989898 }\
    header b { font-size: 14px; font-weight: 600; color: #ededed; flex: 0 1 auto }\
    header span { flex: 1 1 0; min-width: 0 }\
    header b, header span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap }\
    header time { flex: none }\
    .who { flex: none; width: 26px; height: 26px; line-height: 26px; border-radius: 13px; background: #2c2c2c;\
    color: #a6a6a6; font-size: 11px; font-weight: 600; text-align: center }\
    .act { color: #a6a6a6; text-decoration: none }\
    .act:hover { color: #ededed }\
    .mail { contain: content; margin-top: 12px; color: #e8e8e8; overflow-x: auto }\
    .light { background: #fff; color: #111; color-scheme: light; border-radius: 8px; padding: 16px }\
    .files { display: flex; flex-wrap: wrap; gap: 6px 22px; margin-top: 16px; font-size: 13px; color: #8a8a8a }\
    .files a:first-child { color: #ededed; text-decoration: none }\
    .files a:first-child:hover { text-decoration: underline }\
    .earlier { display: block; padding: 14px 0; font-size: 13px }\
    nav { display: flex; flex-wrap: wrap; gap: 8px; padding-top: 22px; border-top: 1px solid #323232 }\
    nav a { display: flex; align-items: center; gap: 8px; height: 34px; padding: 0 14px; border-radius: 8px;\
    font-size: 13px; font-weight: 500; color: #ededed; text-decoration: none }\
    nav a:hover { background: #2c2c2c }\
    nav a:first-child { background: #fff; color: #000 }\
    nav a:first-child:hover { background: #d0d0d0 }\
    nav svg { width: 15px; height: 15px }";

/// What was read once is equal to itself alone.
impl PartialEq for Opened {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// Between the parts of a mail: as discreet as between the mails. Nothing
/// glows around an image held back.
const RULE: &str = "hr { border: 0; border-top: 1px solid #8884 } img:not([src]) { filter: none }";

impl Opened {
    /// To begin with `from`, when it is among them. `address` is that of their
    /// mailbox.
    pub fn new(read: Read, from: Option<&MailId>, address: &str) -> Self {
        let Read { messages, leaves, earlier, first } = read;
        let from = from.and_then(|from| messages.iter().position(|message| message.id == *from));
        let own =
            messages.iter().map(|message| reply::is_sent(message.folder, &message.from.address, address)).collect();
        let has_others = messages.last().is_some_and(|latest| reply::has_others(latest, address));
        let messages = messages.into_iter().map(Rc::new).collect();
        Self { messages, leaves, earlier, first: from.unwrap_or(first), own, has_others }
    }

    pub fn latest(&self) -> &Rc<Message> {
        &self.messages[self.messages.len() - 1]
    }

    pub fn has(&self, id: &MailId) -> bool {
        self.messages.iter().any(|message| message.id == *id)
    }

    pub fn is_conversation(&self) -> bool {
        self.messages.len() > 1
    }

    /// How many mails it has, those not read too.
    pub fn count(&self) -> usize {
        self.earlier + self.messages.len()
    }

    pub fn has_page(&self) -> bool {
        self.messages.iter().any(|message| message.page.is_some())
    }

    /// The pages of those that want images from the internet.
    pub fn remote_pages(&self) -> impl Iterator<Item = &Arc<Page>> {
        self.messages.iter().filter_map(|message| message.page.as_ref()).filter(|page| page.remote)
    }

    /// Which of them show their images from the internet.
    pub fn images(&self, shows: &dyn Fn(&Page) -> bool) -> Vec<bool> {
        self.messages.iter().map(|message| does_show(message, shows)).collect()
    }

    /// The words that ask for the older mails.
    pub fn earlier_words(&self) -> String {
        match self.earlier {
            1 => "Voir le mail précédent".into(),
            count => format!("Voir les {count} mails précédents"),
        }
    }

    /// Who wrote the mail at this place, and to whom.
    pub fn people(&self, at: usize) -> (String, String) {
        let message = &self.messages[at];
        let who = match (self.own[at], message.from.name.trim()) {
            (true, _) => "Moi".to_owned(),
            (false, "") => message.from.address.clone(),
            (false, name) => short_line(name, NAMED),
        };
        let to = [&message.to, &message.cc].map(|line| short_line(line, NAMED));
        let to = to.into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join(", ");
        (who, if to.is_empty() { to } else { format!("à {to}") })
    }

    /// What the page shows of it, when it has one.
    pub fn content(self: &Rc<Self>) -> Option<Content> {
        match self.is_conversation() {
            true => self.has_page().then(|| Content::Conversation(self.clone())),
            false => self.messages[0].page.clone().map(Content::Mail),
        }
    }
}

impl Mails for Opened {
    fn first(&self) -> usize {
        self.first
    }

    fn page(&self, at: usize) -> Option<&Arc<Page>> {
        self.messages.get(at)?.page.as_ref()
    }

    /// All the mails, one after the other. Each is closed in a tree of its own
    /// (a shadow root, which needs no program): its styles stay with it, and it
    /// is drawn inside its own frame only.
    fn html(&self, original: bool, images: &[bool], parts: &dyn Fn(bool) -> String) -> String {
        let mut out = format!("<style>{STYLES}</style>");
        if self.earlier > 0 {
            let words = self.earlier_words();
            out.push_str(&format!("<a class=\"act earlier\" href=\"avant\">{words}</a>"));
        }
        for (at, message) in self.messages.iter().enumerate() {
            let own;
            let remote = images.get(at) == Some(&true);
            let leaf = match self.leaves.get(at).filter(|leaf| !original && leaf.remote == remote) {
                Some(leaf) => leaf,
                None => {
                    own = leaf(at, message, self.earlier + at == 0, original, remote);
                    &own
                }
            };
            let (who, to) = self.people(at);
            let address = if self.own[at] { "" } else { &*message.from.address };
            out.push_str(&format!(
                "<article id=\"m{at}\"><header><div class=\"who\">{}</div><b title=\"{}\">{}</b><span title=\"{to}\">{to}</span>\
                 <a class=\"act\" href=\"repondre/{at}\">Répondre</a><time title=\"{}\">{}</time></header>\
                 <div class=\"mail{}\"><div><template shadowrootmode=\"open\"><style>{}{RULE}</style>{}</template></div></div>",
                escaped(&initial(&who, &message.from.address)),
                escaped(address),
                escaped(&who),
                clock::long(message.date),
                clock::medium(message.date),
                if leaf.is_light { " light" } else { "" },
                parts(leaf.is_light),
                leaf.html,
                to = escaped(&to),
            ));
            if !message.attachments.is_empty() {
                out.push_str("<div class=\"files\">");
                for (file, attachment) in message.attachments.iter().enumerate() {
                    out.push_str(&format!(
                        "<span><a href=\"fichier/{at}/{file}\">{}</a> {} · \
                         <a class=\"act\" href=\"garder/{at}/{file}\">Enregistrer</a></span>",
                        escaped(&files::safe_name(&attachment.name)),
                        weight(attachment.bytes),
                    ));
                }
                out.push_str("</div>");
            }
            out.push_str("</article>");
        }
        out.push_str("<nav>");
        let latest = self.messages.len() - 1;
        for (path, icon, label) in [
            ("repondre", Icon::Reply, "Répondre"),
            ("tous", Icon::ReplyAll, "Répondre à tous"),
            ("transferer", Icon::Forward, "Transférer"),
        ] {
            if path != "tous" || self.has_others {
                out.push_str(&format!("<a href=\"{path}/{latest}\">{}{label}</a>", icon.drawn()));
            }
        }
        out.push_str("</nav>");
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mail_data::{Attachment, Person, Picture};

    pub fn message(at: usize, html: Option<&str>) -> Message {
        let page = html.map(|html| Page {
            html: html.into(),
            images: vec![Picture { kind: "image/png".into(), bytes: vec![at as u8] }],
            remote: false,
            print: String::new(),
            lying: vec![format!("https://p{at}.example/")],
        });
        let summary = Summary {
            id: MailId { account: 1, local: at.to_string() },
            folder: Role::Inbox,
            from: Person { name: "Léa <b>".into(), address: "lea@atelier.example".into() },
            to: "moi@boite.example".into(),
            subject: "Re: Plans".into(),
            preview: String::new(),
            date: 1_798_100_000 + at as i64,
            seen: true,
            starred: false,
            attached: false,
            thread: 1,
        };
        let attachments = vec![Attachment { name: "a\"<i>.pdf".into(), bytes: 2_000 }];
        Message {
            page: page.map(Arc::new),
            body: "Oui\n\nLe 3, Max a écrit :\n> Avant".into(),
            attachments,
            ..unread(&summary, &Error::Missing)
        }
    }

    pub fn opened(messages: Vec<Message>) -> Opened {
        let leaves =
            messages.iter().enumerate().map(|(at, message)| leaf(at, message, at == 0, false, false)).collect();
        Opened::new(Read { first: messages.len() - 1, messages, leaves, earlier: 0 }, None, "moi@boite.example")
    }

    /// From one address of the person to another, both in the app.
    #[test]
    fn only_what_left_this_mailbox_is_from_oneself() {
        let mail = |folder, from: &str| {
            let from = Person { name: "Sam".into(), address: from.into() };
            Message { folder, from, ..message(0, None) }
        };
        let mails = vec![
            mail(Role::Inbox, "sam@autre.example"),
            mail(Role::Archive, "Moi@boite.example"),
            mail(Role::Sent, "alias@boite.example"),
        ];
        let opened = opened(mails);
        assert_eq!([0, 1, 2].map(|at| opened.people(at).0), ["Sam", "Moi", "Moi"]);
    }

    /// Each mail of a conversation is asked for by itself: one that comes later
    /// calls no one, though the lock of the page is open for the others.
    #[test]
    fn a_new_mail_does_not_show_its_images_with_the_others() {
        let mail = |at: usize| {
            let src = format!("https://a.example/{at}.png");
            let message = message(at, Some(&format!("<img src=\"{src}\"><p style=\"background:url({src})\">x</p>")));
            let page = Page { remote: true, print: at.to_string(), ..(**message.page.as_ref().unwrap()).clone() };
            Message { page: Some(Arc::new(page)), ..message }
        };
        let opened = opened(vec![mail(0), message(1, None), mail(2)]);
        for original in [false, true] {
            let shown = |images: &[bool]| {
                let html = opened.html(original, images, &|_| String::new());
                [0, 2].map(|at| html.matches(&format!("https://a.example/{at}.png")).count())
            };
            assert_eq!(shown(&[false; 3]), [0, 0]);
            assert_eq!(shown(&[true, false, false]), [2, 0]);
            assert_eq!(shown(&opened.images(&|_| true)), [2, 2]);
        }
        assert_eq!(opened.remote_pages().map(|page| &*page.print).collect::<Vec<_>>(), ["0", "2"]);
    }

    #[test]
    fn the_page_ends_with_a_reply_to_the_latest() {
        let end = |to: &[&str]| {
            let went_to = to.iter().map(|one| one.to_string()).collect();
            let latest = Message { went_to, ..message(1, Some("<p>b</p>")) };
            let html = opened(vec![message(0, None), latest]).html(false, &[], &|_| String::new());
            html[html.rfind("</article>").unwrap()..].to_owned()
        };
        let alone = end(&["moi@boite.example"]);
        assert!(alone.contains("href=\"repondre/1\"") && alone.contains("href=\"transferer/1\""), "{alone}");
        assert!(!alone.contains("tous/"), "{alone}");
        assert!(end(&["moi@boite.example", "max@atelier.example"]).contains("href=\"tous/1\""));
    }

    #[test]
    fn each_mail_is_closed_in_its_own_part() {
        let trap = "<p>Oui</p></template></div></article><style>article{display:none}";
        let opened = opened(vec![message(0, Some(trap)), message(1, None), message(2, Some("<img src=\"image/0\">"))]);
        for original in [false, true] {
            let html = opened.html(original, &[], &|_| String::new());
            for (part, count) in
                [("<template ", 3), ("</template>", 3), ("<article ", 3), ("</article>", 3), ("</style>", 5)]
            {
                assert_eq!(html.matches(part).count(), count, "{part} : {html}");
            }
            assert!(html.contains("src=\"image/2/0\"") && !html.contains("<b>\"") && !html.contains("<i>"));
            assert_eq!(html.matches("class=\"mail light\"").count(), if original { 2 } else { 0 });
            // Only the text one repeats a mail that is above.
            assert_eq!(html.matches("<details").count(), 1);
        }
    }
}
