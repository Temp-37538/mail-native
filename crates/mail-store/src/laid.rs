//! Adds to a mail that Himalaya built, which is only text, the same as a page:
//! `message compose` takes text alone. Who cannot show the page has the text.

/// The mail with its page beside its text. Nothing when it is not built as
/// expected: it must not leave without its layout, nor broken.
pub fn with_page(message: &str, page: &str) -> Option<String> {
    let kind = kind_of(message)?;
    if kind.to_lowercase().starts_with("text/plain") {
        return both(message, page, &boundary(message));
    }
    if !kind.to_lowercase().starts_with("multipart/mixed") {
        return None;
    }
    // With files, the text is the first part.
    let (_, name) = kind.split_once("boundary=")?;
    let name = match name.strip_prefix('"') {
        Some(name) => name.split('"').next()?,
        None => name.split([';', ' ', '\n']).next()?,
    };
    let line = format!("\n--{name}");
    let first = message.find(&line)? + line.len();
    let first = first + message[first..].find('\n')? + 1;
    let end = first + message[first..].find(&line)?;
    let part = &message[first..end];
    if !kind_of(part)?.to_lowercase().starts_with("text/plain") {
        return None;
    }
    let part = both(part, page, &boundary(message))?;
    Some(format!("{}{part}{}", &message[..first], &message[end..]))
}

/// The value of the header, on one line.
fn kind_of(part: &str) -> Option<String> {
    let (headers, _) = split(part)?;
    let kind = fields(headers).into_iter().find(|field| is(field, "content-type:"))?;
    Some(kind.split_once(':')?.1.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The headers, each with the end of its line, and what follows the blank line.
fn split(part: &str) -> Option<(&str, &str)> {
    if let Some(body) = part.strip_prefix('\n') {
        return Some(("", body));
    }
    let end = part.find("\n\n")?;
    Some((&part[..=end], &part[end + 2..]))
}

/// Each header, with the lines it goes on over.
fn fields(headers: &str) -> Vec<String> {
    let mut fields: Vec<String> = Vec::new();
    for line in headers.split_inclusive('\n') {
        match fields.last_mut() {
            Some(last) if line.starts_with([' ', '\t']) => last.push_str(line),
            _ => fields.push(line.to_owned()),
        }
    }
    fields
}

fn is(field: &str, name: &str) -> bool {
    field.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name))
}

/// A name that no line of the mail has.
fn boundary(message: &str) -> String {
    let names = (0..).map(|number| format!("mise-en-page-{number}"));
    names.into_iter().find(|name| !message.contains(name.as_str())).expect("numbers have no end")
}

/// A part of text, and the page, as two ways to read the same.
fn both(part: &str, page: &str, name: &str) -> Option<String> {
    let (headers, text) = split(part)?;
    let is_content = |field: &String| is(field, "content-");
    let (content, others): (Vec<_>, Vec<_>) = fields(headers).into_iter().partition(is_content);
    Some(format!(
        "{}Content-Type: multipart/alternative; boundary=\"{name}\"\n\n--{name}\n{}\n{text}\n--{name}\n\
         Content-Type: text/html; charset=utf-8\nContent-Transfer-Encoding: base64\n\n{}\n--{name}--\n",
        others.concat(),
        content.concat(),
        base64(page.as_bytes()),
    ))
}

/// In lines short enough for any server.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let line = |bytes: &[u8]| -> String {
        let four = |three: &[u8]| {
            let [a, b, c] = [0, 1, 2].map(|at| three.get(at).copied().unwrap_or_default());
            let all = u32::from_be_bytes([0, a, b, c]);
            let letter = |at: usize| char::from(LETTERS[(all >> (18 - 6 * at)) as usize & 63]);
            [0, 1, 2, 3].map(|at| if at <= three.len() { letter(at) } else { '=' })
        };
        bytes.chunks(3).flat_map(four).collect()
    };
    bytes.chunks(57).map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{body_text, parts::Parts};

    const PAGE: &str = "<p>Un <b>été</b> long, long, long, long, long, long, long, long, long</p>";

    fn read(message: &str) -> (String, String, Vec<String>) {
        let bytes = message.replace('\n', "\r\n").into_bytes();
        let Parts { page, attachments } = Parts::of(&bytes);
        let names = attachments.into_iter().map(|file| file.name).collect();
        (body_text(&bytes), page.expect("a page").html.clone(), names)
    }

    #[test]
    fn base64_is_that_of_the_others() {
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|text| base64(text.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
        assert_eq!(base64(&[255; 58]).lines().map(str::len).collect::<Vec<_>>(), [76, 4]);
    }

    #[test]
    fn a_text_gets_its_page() {
        let mail = "MIME-Version: 1.0\nSubject: x\nContent-Type: text/plain;\n charset=utf-8\n\
                    Content-Transfer-Encoding: quoted-printable\nTo: a@b.example\n\nUn =C3=A9t=C3=A9\n";
        let made = with_page(mail, PAGE).unwrap();
        assert!(
            made.starts_with("MIME-Version: 1.0\nSubject: x\nTo: a@b.example\nContent-Type: multipart/alternative")
        );
        assert!(made.lines().all(|line| line.len() < 80), "{made}");
        let (text, page, files) = read(&made);
        assert_eq!((&*text, files.len()), ("Un été", 0));
        assert!(page.contains("<b>été</b>"), "{page}");
    }

    #[test]
    fn files_stay_beside_the_text() {
        let mail = "Subject: mise-en-page-0\nContent-Type: multipart/mixed; boundary=\"b\"\n\n--b\n\
                    Content-Type: text/plain\n\nUn\n--b\nContent-Type: application/pdf; name=\"a.pdf\"\n\
                    Content-Disposition: attachment; filename=\"a.pdf\"\n\nx\n--b--\n";
        let made = with_page(mail, PAGE).unwrap();
        let (text, page, files) = read(&made);
        assert_eq!((&*text, files), ("Un", vec!["a.pdf".to_owned()]));
        assert!(page.contains("<b>été</b>") && made.contains("mise-en-page-1"));
    }

    #[test]
    fn a_mail_built_otherwise_is_refused() {
        for mail in ["", "Subject: x\n\nUn", "Content-Type: text/html\n\nUn", "Content-Type: multipart/mixed\n\nUn"] {
            assert_eq!(with_page(mail, PAGE), None, "{mail}");
        }
    }
}
