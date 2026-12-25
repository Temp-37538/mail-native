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

/// The words of a search, folded.
pub fn words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_owned).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn accents_and_case_are_ignored() {
        assert_eq!(fold("Réunion À L’Œuvre"), "reunion a l'oeuvre");
        assert_eq!(fold("e\u{301}te\u{301}"), "ete");
        assert_eq!(words("  Été  2026 "), ["ete", "2026"]);
        assert_eq!(fold("درس"), "درس");
    }

    #[test]
    fn a_preview_is_one_short_line() {
        assert_eq!(preview("Bonjour,\n\n  à demain."), "Bonjour, à demain.");
        assert!(preview(&"mot ".repeat(200)).chars().count() <= 160);
    }
}
