//! What is typed in the search field, and which mails it means.
use crate::text::fold;

/// Where a mail holds what is searched: the closest to what is meant first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Found {
    /// In who it is from, or whom it goes to when it was written here.
    People,
    Subject,
    /// In its text, its other people or the names of its files.
    Text,
    /// Nowhere: a word of its people or of its subject is one letter away.
    Near,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    From,
    To,
    Subject,
}

/// The names of the fields, as they are typed before a colon.
const FIELDS: [(&str, Field); 9] = [
    ("de", Field::From),
    ("from", Field::From),
    ("a", Field::To),
    ("pour", Field::To),
    ("to", Field::To),
    ("cc", Field::To),
    ("objet", Field::Subject),
    ("sujet", Field::Subject),
    ("subject", Field::Subject),
];
const FILES: [&str; 3] = ["pj", "fichier", "piece"];

/// `léa "devis cuisine" de:marval objet:facture pj:plan`: each part must be in
/// the mail. All of it is folded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Search {
    /// Anywhere in the mail.
    pub anywhere: Vec<String>,
    /// In the names of its files.
    pub files: Vec<String>,
    /// It has a file, whatever its name.
    has_file: bool,
    fields: Vec<(Field, String)>,
    /// Words one letter away are enough.
    is_near: bool,
}

/// A mail, as a search looks at it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Looked<'a> {
    /// What [`searched`] made of it.
    pub lines: &'a str,
    /// The address of the mailbox, in lower case.
    pub own: &'a str,
    pub is_written: bool,
    pub attached: bool,
    /// Whether each of the words of `anywhere` is in its text or the names of
    /// its files. A word not told is not.
    pub in_text: &'a [bool],
    /// Whether those of `files` are in the names of its files.
    pub in_files: bool,
}

/// What a search looks at in a mail, folded: who it is from, whom it goes to
/// and its subject, one a line.
pub fn searched<'a>(from: &str, to: impl Iterator<Item = &'a str>, subject: &str) -> String {
    let line = |text: &str| fold(text).replace(['\n', '\r'], " ");
    let to: Vec<String> = to.map(line).collect();
    format!("{}\n{}\n{}", line(from), to.join(", "), line(subject))
}

/// The parts of what is typed: a quote holds words together, after a field too.
fn parts(typed: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    for letter in typed.chars() {
        match letter {
            '"' | '«' | '»' | '“' | '”' => quoted = !quoted,
            _ if letter.is_whitespace() && !quoted => parts.push(String::new()),
            _ => parts.last_mut().expect("one at least").push(letter),
        }
    }
    parts
        .iter()
        .map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|part| !part.is_empty())
        .collect()
}

/// Whether `word` begins a word of `text`.
fn begins(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
}

/// Whether the start of `text` is `word` with one letter changed, added, left
/// out, or swapped with the next.
fn is_near(text: &str, word: &str) -> bool {
    // The first letter is seldom the wrong one, and tells far words apart.
    if text.chars().next() != word.chars().next() {
        return false;
    }
    let (text, word): (Vec<char>, Vec<char>) = (text.chars().collect(), word.chars().collect());
    let same = text.iter().zip(&word).take_while(|(a, b)| a == b).count();
    let (text, word) = (&text[same..], &word[same..]);
    let after = |list: &[char], count: usize| list.get(count..).unwrap_or_default().to_vec();
    word.is_empty()
        || text.starts_with(&after(word, 1))
        || !text.is_empty() && (after(text, 1).starts_with(&after(word, 1)) || after(text, 1).starts_with(word))
        || word.len() > 1 && text.len() > 1 && text[..2] == [word[1], word[0]] && text[2..].starts_with(&word[2..])
}

impl Search {
    pub fn new(typed: &str) -> Self {
        let mut search = Self::default();
        for part in parts(&fold(typed)) {
            let (name, value) = part.split_once(':').unwrap_or(("", &part));
            let value = value.trim().to_owned();
            if let Some((_, field)) = FIELDS.iter().find(|(known, _)| *known == name) {
                // Nothing is asked yet of a field just named.
                if !value.is_empty() {
                    search.fields.push((*field, value));
                }
            } else if FILES.contains(&name) {
                search.has_file = true;
                search.files.extend(Some(value).filter(|value| !value.is_empty()));
            } else {
                search.anywhere.push(part);
            }
        }
        search
    }

    /// The same, for when it finds nothing. None when no word is long enough
    /// to be known by its other letters.
    pub fn near(&self) -> Option<Self> {
        let is_long = |word: &String| word.chars().count() >= 4;
        (!self.is_near && self.anywhere.iter().any(is_long)).then(|| Self { is_near: true, ..self.clone() })
    }

    /// Whether a mail is what is searched, and where.
    pub fn find(&self, mail: Looked) -> Option<Found> {
        let Looked { lines, own, is_written, attached, in_text, in_files } = mail;
        let mut each = lines.splitn(3, '\n');
        let [from, to, subject] = [(); 3].map(|()| each.next().unwrap_or_default());
        if self.has_file && !(attached && (self.files.is_empty() || in_files)) {
            return None;
        }
        let holds = |(field, value): &(Field, String)| match field {
            Field::From => from.contains(value),
            Field::To => to.contains(value),
            Field::Subject => subject.contains(value),
        };
        if !self.fields.iter().all(holds) {
            return None;
        }
        let words = &self.anywhere;
        let people = if is_written { to } else { from };
        // All that is received goes to the person: it tells nothing.
        let others = || to.split(", ").filter(|one| own.is_empty() || !one.contains(own));
        let among = |(at, word): (usize, &String)| {
            // A few letters are in the middle of too many words.
            let inside = |text: &str| word.chars().count() >= 3 && text.contains(word);
            in_text.get(at) == Some(&true)
                || begins(from, word)
                || begins(subject, word)
                || inside(from)
                || inside(subject)
                || others().any(|one| begins(one, word))
        };
        if words.iter().all(|word| begins(people, word)) {
            Some(Found::People)
        } else if words.iter().all(|word| begins(people, word) || begins(subject, word)) {
            Some(Found::Subject)
        } else if words.iter().enumerate().all(among) {
            Some(Found::Text)
        } else if self.is_near {
            let near = |(at, word): (usize, &String)| {
                let around = [from, subject].into_iter().chain(others());
                let mut around = around.flat_map(|text| text.split(|c: char| !c.is_alphanumeric()));
                among((at, word)) || word.chars().count() >= 4 && around.any(|one| is_near(one, word))
            };
            words.iter().enumerate().all(near).then_some(Found::Near)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> String {
        let to = ["Moi moi@boite.example", "Zoé zoe@nord.example"];
        searched("Léa Fontanel lea@atelier.example", to.into_iter(), "Devis cuisine n° 12")
    }

    fn look<'a>(lines: &'a str) -> Looked<'a> {
        Looked { lines, own: "moi@boite.example", attached: true, ..Looked::default() }
    }

    /// Of a received mail with a file, whose text holds none of it.
    fn find(typed: &str) -> Option<Found> {
        Search::new(typed).find(look(&lines()))
    }

    #[test]
    fn who_comes_before_what() {
        assert_eq!((find("lea"), find("FONT lea@")), (Some(Found::People), Some(Found::People)));
        assert_eq!((find("cuisine"), find("devis léa")), (Some(Found::Subject), Some(Found::Subject)));
        // Those it also goes to, and the middle of a word.
        assert_eq!((find("zoe"), find("telier")), (Some(Found::Text), Some(Found::Text)));
        assert_eq!(find("lea plage"), None);
        // One's own address, and a few letters in the middle of a word.
        assert_eq!((find("boite"), find("te"), find("à:moi@boite").is_some()), (None, None, true));
        assert_eq!(Search::new("plage").find(Looked { in_text: &[true], ..look(&lines()) }), Some(Found::Text));
        // One word in the text, and one of those it also goes to.
        let search = Search::new("plage zoe");
        assert_eq!(search.find(Looked { in_text: &[true, false], ..look(&lines()) }), Some(Found::Text));
        assert_eq!(search.find(Looked { in_text: &[false, true], ..look(&lines()) }), None);
        // One written here is about whom it goes to.
        assert_eq!(Search::new("zoé").find(Looked { is_written: true, ..look(&lines()) }), Some(Found::People));
    }

    #[test]
    fn a_field_is_looked_at_alone() {
        assert!(find("de:léa").is_some() && find("de:zoé").is_none());
        assert!(find("à:zoé").is_some() && find("à:léa").is_none());
        assert!(find("objet:\"devis cuisine\" de:fontanel").is_some() && find("objet:léa").is_none());
        // Not finished, or no field at all.
        assert!(find("lea objet:").is_some());
        assert_eq!(Search::new("12:30").anywhere, ["12:30"]);
        assert_eq!(Search::new("« Devis  cuisine » léa").anywhere, ["devis cuisine", "lea"]);
        assert_eq!(Search::new("lea \"devis cui").anywhere, ["lea", "devis cui"]);
    }

    #[test]
    fn files_are_found_by_their_names() {
        let search = Search::new("pj:Plan léa");
        assert_eq!(search.files, ["plan"]);
        let found = |attached, in_files| search.find(Looked { attached, in_files, ..look(&lines()) }).is_some();
        assert_eq!((found(true, true), found(true, false), found(false, true)), (true, false, false));
        assert!(find("pj:").is_some());
        assert!(Search::new("pj:").find(Looked { attached: false, ..look(&lines()) }).is_none());
    }

    #[test]
    fn one_wrong_letter_is_forgiven_when_nothing_else_is_found() {
        let near = |typed: &str| Search::new(typed).near()?.find(look(&lines()));
        for typed in ["fontenel", "fntanel", "fonttanel", "fotnanel", "cuisne", "fontenel devis", "fontanl"] {
            assert_eq!((typed, find(typed), near(typed)), (typed, None, Some(Found::Near)));
        }
        for typed in ["fontanier", "zontanel", "lex", "fontenel plage"] {
            assert_eq!((typed, near(typed)), (typed, None));
        }
        let near = Search::new("fontenel plage").near().unwrap();
        assert_eq!(near.find(Looked { in_text: &[false, true], ..look(&lines()) }), Some(Found::Near));
    }
}
