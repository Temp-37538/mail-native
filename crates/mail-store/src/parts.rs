//! What a mail is made of: the page its sender laid out, the images inside
//! it, the files beside it.
use crate::page;
use mail_data::{Attachment, Page, Picture};
use mime::tree::{cst::MimeCst, entity::MimeEntity};
use std::{borrow::Cow, sync::Arc};

pub struct Parts {
    pub page: Option<Arc<Page>>,
    pub attachments: Vec<Attachment>,
}

impl Parts {
    pub fn of(mail: &[u8]) -> Self {
        let tree = MimeCst::parse(mail);
        let lists = tree.root.body_lists();
        // Beside text parts alone, the text is shown as it always was.
        let laid_out = lists.html.iter().any(|part| part.content_type().is("text", "html"));
        let page = laid_out.then(|| shown(&lists.html, &lists.attachments)).flatten().map(Arc::new);
        let attachments = beside(&tree).iter().map(|part| Attachment { name: name(part), bytes: size(part) }).collect();
        Self { page, attachments }
    }
}

/// The content of the attachment at this place.
pub fn attachment(mail: &[u8], at: usize) -> Option<Vec<u8>> {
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
    let candidates: Vec<(String, &MimeEntity)> =
        others.iter().chain(parts).filter_map(|part| Some((content_id(part)?, *part))).collect();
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
            let mut known: Vec<(String, usize)> = Vec::new();
            let made = page::harmless(&text, &mut lying, &mut |id| {
                if let Some((_, at)) = known.iter().find(|(seen, _)| seen == id) {
                    return Some(*at);
                }
                let (_, part) = candidates.iter().find(|(known, _)| known == id)?;
                images.push(picture(part)?);
                known.push((id.to_owned(), images.len() - 1));
                Some(images.len() - 1)
            })?;
            whole.push_str(&made.html);
            remote |= made.remote;
        } else {
            whole.push_str(&page::of_text(&text));
        }
    }
    Some(Page { html: whole, images, remote, lying })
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
    let in_page = |part: &MimeEntity| {
        let attached = part.disposition().is_some_and(|how| how.is("attachment"));
        !attached && picture(part).is_some() && content_id(part).is_some_and(|id| page::names(&pages, &id))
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
    fn a_text_has_no_page() {
        let parts = Parts::of(b"Subject: x\r\n\r\nBonjour");
        assert_eq!((parts.page, parts.attachments), (None, Vec::new()));
    }
}
