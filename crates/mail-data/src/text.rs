//! Text made ready to be searched.

/// Lower case, without the accents of the Latin letters.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        match letter {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' | 'ì' => out.push('i'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            '’' => out.push('\''),
            // Accents written apart from their letter.
            '\u{300}'..='\u{36f}' => {}
            other => out.push(other),
        }
    }
    out
}

/// Whether a folder is one that Outlook keeps for its other programs, or is
/// in one. It is named in the language of the mailbox.
pub fn is_of_outlook(name: &str) -> bool {
    const NAMES: [&str; 10] = [
        "outbox",
        "boite d'envoi",
        "notes",
        "conversation history",
        "historique des conversations",
        "sync issues",
        "problemes de synchronisation",
        "rss feeds",
        "flux rss",
        "journal",
    ];
    let first = fold(name.split('/').next().unwrap_or_default()).replace('’', "'");
    // « Problèmes de synchronisation (cet ordinateur uniquement) ».
    let first = first.split(" (").next().unwrap_or_default();
    NAMES.contains(&first)
}

/// What cannot be seen, or turns the letters around it: « exe.pdf ».
pub fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// A text whose every word shows: on one line, with nothing hidden in it nor
/// pushed away by blanks. What joins letters or emojis stays.
pub fn one_line(text: &str) -> String {
    let joins = |c: char| matches!(c, '\u{61c}' | '\u{200c}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}');
    let seen: String = text.chars().filter(|c| c.is_whitespace() || joins(*c) || !is_hidden(*c)).collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The same, no longer than what a window can lay out in no time.
pub fn short_line(text: &str, most: usize) -> String {
    let start = text.char_indices().nth(most * 4).map_or(text, |(end, _)| &text[..end]);
    let line = one_line(start);
    match line.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// Whether this is one address, whole, and nothing else.
pub fn is_address(text: &str) -> bool {
    let bad = |c: char| c.is_whitespace() || is_hidden(c) || "@,;:<>()[]\\\"".contains(c);
    let plain = |part: &str| !part.is_empty() && !part.chars().any(bad);
    text.split_once('@').is_some_and(|(user, host)| plain(user) && plain(host) && host.contains('.'))
}

/// What separates the people of a « À » field.
const BETWEEN: [char; 3] = [',', ';', '\n'];

/// The people of a « À » field, each as written: `Léa <lea@a.example>`.
pub fn people(line: &str) -> impl Iterator<Item = &str> {
    line.split(BETWEEN).map(str::trim).filter(|one| !one.is_empty())
}

/// The address of one of them, in lower case: what the mail goes to.
pub fn address_of(person: &str) -> Option<String> {
    let person = person.trim();
    let inside = match (person.find('<'), person.rfind('>')) {
        (Some(open), Some(close)) if open < close => &person[open + 1..close],
        _ => person,
    };
    let inside = inside.trim().to_lowercase();
    Some(inside.trim_start_matches("mailto:").to_owned()).filter(|address| is_address(address))
}

/// What someone wrote, then the mail they answer, which their program put after
/// it. That is empty when there is none, or when they wrote around or under it.
pub fn split_quote(text: &str) -> (&str, &str) {
    let mut lines = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, line.trim()));
        at += line.len();
    }
    // As Outlook does: a line, then who wrote the mail.
    let is_rule = |line: &str| line.len() > 20 && line.chars().all(|c| c == '_');
    let outlook = lines.windows(2).position(|two| {
        let is_from = ["De :", "De\u{a0}:", "From:", "De:"].iter().any(|from| two[1].1.starts_with(from));
        is_from && (is_rule(two[0].1) || two[0].1.starts_with("-----"))
    });
    // As the others: each line begins with « > », to the end.
    let first = lines.iter().rposition(|(_, line)| !line.is_empty() && !line.starts_with('>')).map_or(0, |at| at + 1);
    let quoted = lines[first..].iter().any(|(_, line)| line.starts_with('>')).then(|| {
        // « Le 3 janvier, Léa a écrit : », on two lines when it is long.
        let begins = |line: &str| line.starts_with("Le ") || line.starts_with("On ");
        match first.checked_sub(1).filter(|at| lines[*at].1.ends_with(':')) {
            Some(at) if begins(lines[at].1) => at,
            Some(at) if at > 0 && begins(lines[at - 1].1) => at - 1,
            _ => first,
        }
    });
    let start = outlook.into_iter().chain(quoted).min().map_or(text.len(), |at| lines[at].0);
    match text[..start].trim().is_empty() {
        true => (text, ""),
        false => (text[..start].trim_end(), text[start..].trim_end()),
    }
}

/// The start of a mail on one line.
pub fn preview(body: &str) -> String {
    let mut out = String::new();
    for word in body.split_whitespace() {
        if out.chars().count() + word.chars().count() > 160 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The part of a text where the first of these words begins a word, on one
/// line. The words are folded.
pub fn passage(text: &str, words: &[String]) -> Option<String> {
    const BEFORE: usize = 40;
    const LONGEST: usize = 160;
    let mut folded = String::with_capacity(text.len());
    // Where each letter of the text begins, there and once folded.
    let mut letters = Vec::with_capacity(text.len());
    let mut buffer = [0; 4];
    for (at, letter) in text.char_indices() {
        letters.push((folded.len(), at));
        match letter {
            _ if letter.is_ascii() => folded.push(letter.to_ascii_lowercase()),
            _ => folded += &fold(letter.encode_utf8(&mut buffer)),
        }
    }
    let begins = |at: &usize| !folded[..*at].ends_with(char::is_alphanumeric);
    let first = |word: &String| folded.match_indices(&**word).map(|(at, _)| at).find(begins);
    let found = words.iter().filter(|word| !word.is_empty()).filter_map(first).min()?;
    let letter = letters.partition_point(|(folded, _)| *folded <= found).checked_sub(1)?;
    let start = letter.saturating_sub(BEFORE);
    let word = letters[letter].1;
    let before = &text[letters[start].1..word];
    // Not from the middle of a word.
    let cut = if start == 0 { 0 } else { before.find(char::is_whitespace).unwrap_or(before.len()) };
    let shown = short_line(&text[letters[start].1 + cut..], LONGEST);
    Some(if start == 0 { shown } else { format!("…{shown}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_told_from_what_it_repeats() {
        let split = |text| split_quote(text);
        assert_eq!(
            split("Oui.\n\nLe 3, Léa a écrit :\n> Tu viens ?\n>\n> Léa\n"),
            ("Oui.", "Le 3, Léa a écrit :\n> Tu viens ?\n>\n> Léa")
        );
        assert_eq!(split("Oui.\n\nLe lun. 3 janv. à 10:00, Léa\n<lea@a.example> a écrit :\n\n> Bon").0, "Oui.");
        assert_eq!(split("Oui.\n> Bon").1, "> Bon");
        let outlook = format!("Oui.\n{}\nDe : Léa\nObjet : x\n\nBon", "_".repeat(32));
        assert_eq!(split(&outlook).0, "Oui.");
        // Under it, between its lines, nothing else, and nothing repeated.
        for text in ["> Bon\nOui.", "> Un\nOui.\n> Deux\nNon.", "> Bon", "Oui :\nnon", ""] {
            assert_eq!(split(text), (text, ""));
        }
    }

    #[test]
    fn folders_of_outlook_are_known() {
        for name in ["Problèmes de synchronisation/Conflits", "Sync Issues (This computer only)", "Boîte d’envoi"] {
            assert!(is_of_outlook(name), "{name}");
        }
        for name in ["Blocked", "Projets/Notes", "Notes de frais", "Projets"] {
            assert!(!is_of_outlook(name), "{name}");
        }
    }

    #[test]
    fn only_one_plain_address_is_taken() {
        assert!(is_address("essai.mail+1@example.org") && is_address("zoé@exemple.fr"));
        for text in ["", "essai", "essai@", "@example.org", "a@b.org, c@d.org", "a b@example.org", "a@localhost"] {
            assert!(!is_address(text), "{text}");
        }
        for hidden in ['\u{200b}', '\u{202e}', '\u{a0}', '\0', '\u{ad}'] {
            assert!(!is_address(&format!("a{hidden}@example.org")), "{hidden:?}");
        }
    }

    #[test]
    fn each_person_of_a_line_is_told_by_where_the_mail_goes() {
        let line = "Léa <Lea@A.example>; b@c.example,, \n x";
        let all: Vec<_> = people(line).map(address_of).collect();
        assert_eq!(all, [Some("lea@a.example".into()), Some("b@c.example".into()), None]);
        assert_eq!(address_of("a@b.example          c@d.example"), None);
    }

    #[test]
    fn nothing_hides_in_a_line() {
        assert_eq!(one_line("❤\u{fe0f}  👨\u{200d}👧"), "❤\u{fe0f} 👨\u{200d}👧");
        assert_eq!((&*short_line("abc  d", 4), &*short_line("abc  de", 4)), ("abc…", "abc…"));
        assert_eq!(short_line("a b", 3), "a b");
        assert_eq!(one_line(" a \u{a0}\u{200b}  b\r\nc\u{202e}d "), "a b cd");
    }

    #[test]
    fn accents_and_case_are_ignored() {
        assert_eq!(fold("Réunion À L’Œuvre"), "reunion a l'oeuvre");
        assert_eq!(fold("e\u{301}te\u{301}"), "ete");
        assert_eq!(fold("درس"), "درس");
    }

    #[test]
    fn a_passage_is_around_the_first_word_found() {
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let text = "Bonjour,\n\nVoici la première page du dossier de l’été, avec le cœur du\nprojet : la réunion.";
        assert_eq!(passage(text, &words(&["bonj"])).unwrap(), one_line(text));
        let found = passage(text, &words(&["reunion", "coeur"])).unwrap();
        assert!(found.starts_with('…') && found.ends_with("avec le cœur du projet : la réunion."), "{found}");
        // Not in the middle of a word.
        assert_eq!(passage(text, &words(&["union", ""])), None);
        assert!(passage(&"mot ".repeat(200), &words(&["mot"])).unwrap().chars().count() <= 162);
    }

    #[test]
    fn a_preview_is_one_short_line() {
        assert_eq!(preview("Bonjour,\n\n  à demain."), "Bonjour, à demain.");
        assert!(preview(&"mot ".repeat(200)).chars().count() <= 160);
    }
}
