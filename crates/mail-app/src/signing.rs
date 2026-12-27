//! Where the signature of an address is in a mail being written: under what is
//! typed, above the mail answered.
use crate::{pen::Page, reply::typed};
use mail_data::{Bold, Draft};
use mail_store::Signature;

const ABOVE: &str = "\n\n";

/// A new mail that ends with the signature, or an answer that has it `above`
/// what it quotes.
pub fn signed(mut draft: Draft, signature: &Signature, above: bool) -> Draft {
    if signature.text.is_empty() {
        return draft;
    }
    let at = if above { 0 } else { draft.body.len() };
    let words = format!("{ABOVE}{}", signature.text);
    draft.body.insert_str(at, &words);
    draft.bold.replaced(at..at, words.len(), false);
    draft.bold.add(at + ABOVE.len(), &signature.bold);
    draft
}

/// Where it is, on lines of its own, unless the person took it off or changed
/// it. A mail quoted below may have the same.
pub fn place(body: &str, signature: &Signature) -> Option<usize> {
    let text = &*signature.text;
    let above = &body[..typed(body)];
    let is_alone = |at: &usize| {
        (*at == 0 || above[..*at].ends_with('\n'))
            && (above[at + text.len()..].is_empty() || above[at + text.len()..].starts_with('\n'))
    };
    above.rmatch_indices(text).map(|(at, _)| at).find(is_alone).filter(|_| !text.is_empty())
}

/// Where typing goes on in a draft: above the signature and what is quoted.
pub fn caret(body: &str, signature: &Signature) -> usize {
    place(body, signature).map_or(typed(body), |at| body[..at].trim_end_matches('\n').len())
}

/// The mail leaves from another address: its signature takes the place of the
/// other, if that one is still there.
pub fn resigned(mut page: Page, old: &Signature, new: &Signature) -> Option<Page> {
    if old == new {
        return None;
    }
    let (part, above) = if old.text.is_empty() {
        let at = typed(&page.text);
        (at..at, ABOVE)
    } else {
        let at = place(&page.text, old)?;
        let blank = if new.text.is_empty() && page.text[..at].ends_with(ABOVE) { ABOVE.len() } else { 0 };
        (at - blank..at + old.text.len(), "")
    };
    let at = part.start + above.len();
    let caret = page.caret;
    // Typed right above, the caret stays there.
    let before = caret.0.max(caret.1) <= part.start;
    page.put(part, &format!("{above}{}", new.text), false);
    page.bold.add(at, &new.bold);
    if before {
        page.caret = caret;
    }
    Some(page)
}

/// Without the blank lines around it, which the mail has already.
pub fn trimmed(text: &str, bold: &Bold) -> Signature {
    let start = text.len() - text.trim_start_matches(['\n', '\r']).len();
    let end = text.trim_end().len().max(start);
    Signature { text: text[start..end].to_owned(), bold: bold.within(start..end) }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn signature(text: &str) -> Signature {
        Signature { text: text.into(), bold: Bold::of(Some(0..3), text) }
    }

    #[test]
    fn a_mail_ends_with_it_and_an_answer_has_it_above_the_quote() {
        let sig = signature("Zoé M.");
        let new = signed(Draft { body: "Salut".into(), ..Draft::default() }, &sig, false);
        assert_eq!((&*new.body, new.bold.parts()), ("Salut\n\nZoé M.", &[][..]));
        let sig = signature("Zoe M.");
        let quote = "\n\nLe 3 mai, Léa a écrit :\n> Oui\n";
        let answer = signed(Draft { body: quote.into(), ..Draft::default() }, &sig, true);
        assert_eq!(answer.body, format!("\n\nZoe M.{quote}"));
        assert_eq!(answer.bold.parts(), [2..5]);
        assert_eq!(caret(&answer.body, &sig), 0);
        assert_eq!(caret(&format!("Merci{}", answer.body), &sig), 5);
        assert_eq!(signed(Draft::default(), &Signature::default(), true), Draft::default());
    }

    #[test]
    fn it_follows_the_address_unless_the_person_changed_it() {
        let (old, new, none) = (signature("Zoe"), signature("Atelier\nZoe"), Signature::default());
        let page = |text: &str| Page { text: text.into(), bold: Bold::default(), caret: (2, 2) };
        let turned =
            |text: &str, old, new| resigned(page(text), old, new).map(|page| (page.text, page.bold, page.caret));
        let (text, bold, caret) = turned("Ok\n\nZoe", &old, &new).unwrap();
        assert_eq!((&*text, bold.parts(), caret), ("Ok\n\nAtelier\nZoe", &[4..7][..], (2, 2)));
        assert_eq!(turned("Ok\n\nZoe", &old, &none).unwrap().0, "Ok");
        assert_eq!(turned("Ok", &none, &old).unwrap().0, "Ok\n\nZoe");
        // The one of a mail passed on is not touched.
        let passed = "Ok\n\n---------- Mail transféré ----------\nZoe";
        assert_eq!(turned(passed, &old, &new), None);
        assert_eq!(turned("Ok\n\nZoey", &old, &new), None);
        assert_eq!(turned("Ok\n\nZoe", &old, &old), None);
    }

    #[test]
    fn blank_lines_around_it_go() {
        let one = trimmed("\n\nZoe M. \n", &Bold::of(Some(2..5), "\n\nZoe M. \n"));
        assert_eq!((&*one.text, one.bold.parts()), ("Zoe M.", &[0..3][..]));
        assert_eq!(trimmed("\n \n", &Bold::default()).text, "");
    }
}
