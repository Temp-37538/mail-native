//! What a mail is made of: the page its sender laid out, the images inside
//! it, the files beside it.
use crate::page;
use mail_data::{Attachment, Page, Picture};
use mime::tree::{cst::MimeCst, entity::MimeEntity};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Shown in the place of a mail that [`is_readable`] refuses.
pub const REFUSED: &str = "Ce mail est construit de façon anormale : l'appli ne l'ouvre pas.";

pub struct Parts {
    pub page: Option<Arc<Page>>,
    pub attachments: Vec<Attachment>,
}

/// Whether a mail can be taken apart in a short time. The parser copies the
/// parameters of a field again at each word: a few megabytes of them, which
/// no real mail has, would hold everything for minutes.
pub fn is_readable(mail: &[u8]) -> bool {
    // The square of 32 KB, more than any real file name takes.
    const MOST: usize = 1 << 30;
    let (mut spent, mut field) = (0, 0);
    let is_costly = |line: &[u8]| {
        let name = line.split(|byte| *byte == b':').next().unwrap_or_default().trim_ascii();
        name.eq_ignore_ascii_case(b"content-type") || name.eq_ignore_ascii_case(b"content-disposition")
    };
    for line in mail.split(|byte| *byte == b'\n') {
        if field > 0 && matches!(line.first(), Some(b' ' | b'\t')) {
            field += line.len();
            continue;
        }
        spent += field * field;
        field = if is_costly(line) { line.len() } else { 0 };
        if spent > MOST {
            return false;
        }
    }
    spent + field * field <= MOST
}

impl Parts {
    pub fn of(mail: &[u8]) -> Self {
        if !is_readable(mail) {
            return Self { page: None, attachments: Vec::new() };
        }
        let tree = MimeCst::parse(mail);
        let lists = tree.root.body_lists();
        // Beside text parts alone, the text is shown as it always was.
        let laid_out = lists.html.iter().any(|part| part.content_type().is("text", "html"));
        let page = laid_out.then(|| shown(&lists.html, &lists.attachments)).flatten();
        let page = page.map(|page| Arc::new(if page.remote { Page { print: print(mail), ..page } } else { page }));
        let attachments = beside(&tree).iter().map(|part| Attachment { name: name(part), bytes: size(part) }).collect();
        Self { page, attachments }
    }
}

/// What tells a mail from all others: every byte of it, not its `Message-ID`,
/// which its sender could give to the next one.
fn print(mail: &[u8]) -> String {
    blake3::hash(mail).to_string()
}

/// The content of the attachment at this place.
pub fn attachment(mail: &[u8], at: usize) -> Option<Vec<u8>> {
    if !is_readable(mail) {
        return None;
    }
    let tree = MimeCst::parse(mail);
    let files = beside(&tree);
    let part = files.get(at)?;
    Some(match part.decoded() {
        Some(bytes) => bytes.into_owned(),
        None => content(part),
    })
}

/// A page of the parts to show, one after the other. None when one of them
/// cannot be read for sure: the text is shown then.
fn shown(parts: &[&MimeEntity], others: &[&MimeEntity]) -> Option<Page> {
    let mut images = Vec::new();
    let mut whole = String::new();
    let mut remote = false;
    let mut lying = Vec::new();
    let mut candidates: HashMap<String, &MimeEntity> = HashMap::new();
    for part in others.iter().chain(parts) {
        if let Some(id) = content_id(part) {
            candidates.entry(id).or_insert(part);
        }
    }
    // The place of each image asked for, or that there is none: a page may
    // ask thousands of times.
    let mut known: HashMap<String, Option<usize>> = HashMap::new();
    for part in parts {
        if let Some(picture) = picture(part) {
            // Images between two texts, as Apple's Mail sends them.
            if content_id(part).is_none() {
                whole.push_str(&format!("<p><img src=\"image/{}\"></p>", images.len()));
                images.push(picture);
            }
            continue;
        }
        let text = readable(part)?;
        if part.content_type().is("text", "html") {
            let made = page::harmless(&text, &mut lying, &mut |id| {
                let part = candidates.get(id)?;
                *known.entry(id.to_owned()).or_insert_with(|| {
                    images.push(picture(part)?);
                    Some(images.len() - 1)
                })
            })?;
            whole.push_str(&made.html);
            remote |= made.remote;
        } else {
            whole.push_str(&page::of_text(&text));
        }
    }
    Some(Page { html: whole, images, remote, print: String::new(), lying })
}

/// The files to offer: neither the images the page shows, nor the seals of a
/// signed mail.
fn beside<'t, 'a>(tree: &'t MimeCst<'a>) -> Vec<&'t MimeEntity<'a>> {
    let lists = tree.root.body_lists();
    let pages: String = lists
        .html
        .iter()
        .filter(|part| part.content_type().is("text", "html"))
        .filter_map(|part| readable(part))
        .collect();
    let shown: HashSet<String> = page::ids(&pages);
    let in_page = |part: &MimeEntity| {
        let attached = part.disposition().is_some_and(|how| how.is("attachment"));
        !attached && picture(part).is_some() && content_id(part).is_some_and(|id| shown.contains(&id))
    };
    let seal = |part: &MimeEntity| {
        let kind = part.content_type();
        ["pgp-signature", "pkcs7-signature", "x-pkcs7-signature"].iter().any(|sub| kind.is("application", sub))
    };
    lists.attachments.into_iter().filter(|part| !in_page(part) && !seal(part)).collect()
}

/// Its text, whatever the alphabet it says it has.
fn readable<'t>(part: &'t MimeEntity) -> Option<Cow<'t, str>> {
    part.text().or_else(|| Some(String::from_utf8_lossy(&part.decoded()?).into_owned().into()))
}

/// An image a page may show. Never an SVG, which is a document of its own.
fn picture(part: &MimeEntity) -> Option<Picture> {
    let kind = part.content_type();
    let sub = ["png", "jpeg", "jpg", "gif", "webp", "bmp", "avif"].into_iter().find(|sub| kind.is("image", sub))?;
    Some(Picture { kind: format!("image/{sub}"), bytes: part.decoded()?.into_owned() })
}

fn content_id(part: &MimeEntity) -> Option<String> {
    let field = part.header.get("Content-ID")?;
    let id = String::from_utf8_lossy(&field.unfolded()).trim().trim_matches(['<', '>']).to_owned();
    (!id.is_empty()).then_some(id)
}

fn name(part: &MimeEntity) -> String {
    match part.attachment_name().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()) {
        Some(name) => name,
        None if part.content_type().is("message", "rfc822") => "Mail joint.eml".into(),
        None if part.content_type().is("text", "calendar") => "Invitation.ics".into(),
        None => "Sans nom".into(),
    }
}

fn size(part: &MimeEntity) -> u64 {
    part.decoded_len().unwrap_or_else(|| content(part).len()) as u64
}

/// What comes after the headers, as it is: a mail inside a mail.
fn content(part: &MimeEntity) -> Vec<u8> {
    part.to_bytes().split_off(part.header.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "Content-Type: multipart/mixed; boundary=a\r\n\r\n\
        --a\r\nContent-Type: multipart/related; boundary=b\r\n\r\n\
        --b\r\nContent-Type: multipart/alternative; boundary=c\r\n\r\n\
        --c\r\nContent-Type: text/plain\r\n\r\nBonjour\r\n\
        --c\r\nContent-Type: text/html\r\n\r\n<b>Bonjour</b><img src=\"cid:logo@x\">\r\n--c--\r\n\
        --b\r\nContent-Type: image/png; name=logo.png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\nQUJD\r\n--b--\r\n\
        --a\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nREVG\r\n\
        --a\r\nContent-Type: message/rfc822\r\n\r\nSubject: dedans\r\n\r\nTexte\r\n--a--\r\n";

    #[test]
    fn a_mail_comes_apart() {
        let Parts { page, attachments } = Parts::of(MAIL.as_bytes());
        let page = page.unwrap();
        assert_eq!(page.html.trim(), "<b>Bonjour</b><img src=\"image/0\">");
        assert_eq!((page.images.len(), &*page.images[0].bytes, page.remote), (1, &b"ABC"[..], false));
        let names: Vec<_> = attachments.iter().map(|file| (&*file.name, file.bytes)).collect();
        assert_eq!(names[0], ("plan.pdf", 3));
        assert_eq!(names[1].0, "Mail joint.eml");
        assert_eq!(attachment(MAIL.as_bytes(), 0).unwrap(), b"DEF");
        assert!(attachment(MAIL.as_bytes(), 1).unwrap().starts_with(b"Subject: dedans"));
        assert_eq!(attachment(MAIL.as_bytes(), 2), None);
    }

    #[test]
    fn a_mail_that_wants_images_is_told_from_the_others() {
        let print = |id: &str, src: &str| {
            let mail = format!("Message-ID: <{id}>\r\nContent-Type: text/html\r\n\r\n<img src=\"{src}\">");
            Parts::of(mail.as_bytes()).page.unwrap().print.clone()
        };
        let one = print("a", "https://a.example/1");
        assert_eq!((one.len(), &one), (64, &print("a", "https://a.example/1")));
        assert!(one != print("a", "https://a.example/2") && one != print("b", "https://a.example/1"));
        assert_eq!(print("a", "data:image/png;base64,AA=="), "");
    }

    /// Each of these took minutes, or ended the program: a mail anyone can
    /// send. The time is wide, for a slow computer.
    #[test]
    fn a_mail_made_to_hold_the_window_does_not() {
        let start = std::time::Instant::now();
        let related = |page: &str, headers: &str| {
            format!(
                "Content-Type: multipart/related; boundary=b\r\n\r\n--b\r\nContent-Type: text/html\r\n\r\n{page}\r\n\
                 --b\r\nContent-ID: <a>\r\n{headers}\r\nx\r\n--b--\r\n"
            )
        };
        let picture = "Content-Type: image/png\r\n";
        let names: String = (0..100_000).map(|at| format!(" a{at}=1")).collect();
        let mails = [
            related(&"cid:".repeat(250_000), picture),
            related(&format!("<style>{}</style>", "cid:a;".repeat(100_000)), &"X:\r\n".repeat(200_000)),
            related(&format!("<p{names}>x</p>"), picture),
            related(&format!("<p style='{}'>x</p>", "(".repeat(500_000)), picture),
            related(&format!("{}{}", "<b>".repeat(100_000), "</i>".repeat(100_000)), picture),
            related("x", &format!("Content-Disposition: attachment; a=b\r\n {}\r\n", "x ".repeat(500_000))),
            format!(
                "Content-Type: text/plain{}\r\n\r\nx",
                (0..150_000).fold(String::new(), |all, at| all + &format!(";a{at}=1"))
            ),
        ];
        for (at, mail) in mails.iter().enumerate() {
            let begun = std::time::Instant::now();
            let parts = Parts::of(mail.as_bytes());
            if let Some(page) = &parts.page {
                crate::dark(&page.html);
            }
            let text = crate::body_text(mail.as_bytes());
            assert_eq!(text == REFUSED, at >= 5, "{at}");
            println!("{at} : {:?}", begun.elapsed());
        }
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    }

    #[test]
    fn an_image_shown_twice_is_kept_once() {
        let html = "--a\r\nContent-Type: text/html\r\n\r\n<p><img src=\"cid:logo@x\"></p>\r\n";
        let logo = "--a\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\n\r\nABC\r\n";
        let mail = format!("Content-Type: multipart/mixed; boundary=a\r\n\r\n{html}{html}{html}{logo}--a--\r\n");
        let page = Parts::of(mail.as_bytes()).page.unwrap();
        assert_eq!((page.images.len(), page.html.matches("image/0").count()), (1, 3), "{}", page.html);
    }

    #[test]
    fn a_long_mail_is_no_strange_mail() {
        let name = "Relevé de compte ".repeat(200);
        let part = format!("--a\r\nContent-Disposition: attachment;\r\n filename=\"{name}\"\r\n\r\nx\r\n");
        let mail = format!("Content-Type: multipart/mixed; boundary=a\r\n\r\n{}--a--", part.repeat(50));
        assert!(is_readable(mail.as_bytes()));
        assert_eq!(Parts::of(mail.as_bytes()).attachments.len(), 50);
    }

    #[test]
    fn a_text_has_no_page() {
        let parts = Parts::of(b"Subject: x\r\n\r\nBonjour");
        assert_eq!((parts.page, parts.attachments), (None, Vec::new()));
    }
}
