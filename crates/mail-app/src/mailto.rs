//! A « mailto: » link, pressed in a browser once this app is the one for mails.
use mail_data::Draft;

/// The mail a link asks for, or none if it is another kind of link. It only
/// fills in the page: the person sends. Any site can write such a link, so
/// fields other than these are left out.
pub fn draft(url: &str) -> Option<Draft> {
    let (scheme, rest) = url.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("mailto") {
        return None;
    }
    let (to, fields) = rest.split_once('?').unwrap_or((rest, ""));
    let mut people = vec![decoded(to)];
    let mut draft = Draft::default();
    for (name, value) in fields.split('&').filter_map(|field| field.split_once('=')) {
        let value = decoded(value);
        match name.to_ascii_lowercase().as_str() {
            "to" => people.push(value),
            "subject" => draft.subject = one_line(&value),
            "body" => draft.body = value.replace("\r\n", "\n").replace('\r', "\n"),
            _ => {}
        }
    }
    people.retain(|person| !person.trim().is_empty());
    draft.to = one_line(&people.join(", "));
    Some(draft)
}

fn one_line(text: &str) -> String {
    text.split(['\r', '\n']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `%C3%A9` is é. A `+` is one: only forms write spaces so.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| bytes.get(at + 1..at + 3)).flatten();
        let code = code.filter(|code| code.iter().all(u8::is_ascii_hexdigit));
        match code.and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_fills_in_the_mail() {
        let draft =
            draft("MAILTO:lea%2Bsalon@x.example?subject=D%C3%A9jeuner%20%3F&to=b@x.example&body=a%0D%0Ab+c&x=1");
        let draft = draft.unwrap();
        assert_eq!(draft.to, "lea+salon@x.example, b@x.example");
        assert_eq!((&*draft.subject, &*draft.body), ("Déjeuner ?", "a\nb+c"));
        assert!(draft.answers.is_none());
    }

    #[test]
    fn a_strange_link_does_no_harm() {
        assert!(super::draft("https://x.example").is_none());
        assert_eq!(super::draft("mailto:").unwrap(), Draft::default());
        let draft =
            super::draft("mailto:a@x.example%0D%0ABcc:b@x.example?subject=x%0AY:%20z&attach=C:\\secret&body=%é%2")
                .unwrap();
        assert!(!draft.to.contains(['\r', '\n']) && !draft.subject.contains('\n'));
        assert_eq!(draft.body, "%é%2");
    }
}
